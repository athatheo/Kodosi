use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU32, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use bytes::Bytes;
use stream::{
    Codec, Encoded, FrameKind, Region,
    detail::{BLOCK, MAX_PIXELS, MAX_REFRESH, MAX_TILE_PIXELS, Update},
};

use crate::{Output, Settings, retry_after};
#[cfg(target_os = "macos")]
use crate::{Picture, videotoolbox::Original};

const SETTLE: Duration = Duration::from_millis(160);
const EDIT: Duration = Duration::from_millis(65);
const MOVING: Duration = Duration::from_millis(450);
static STAMPS: AtomicU32 = AtomicU32::new(1);

pub(crate) struct Layer {
    output: Arc<dyn Output>,
    bitrate: u32,
    worker: Option<Worker>,
}

struct Worker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

#[cfg(target_os = "macos")]
struct Rounding {
    before: Original,
    until: Instant,
    pending: Vec<u8>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub(crate) struct Ticket {
    shared: Weak<Shared>,
    stamp: u32,
}

#[cfg(target_os = "linux")]
impl Ticket {
    pub(crate) fn refine(&self, limit: usize) -> Vec<[u16; 4]> {
        let Some(shared) = self.shared.upgrade() else {
            return Vec::new();
        };
        let mut state = shared.lock();
        if state.reset || state.stamp != self.stamp {
            return Vec::new();
        }
        state.refine(limit, Instant::now())
    }
}

impl Layer {
    #[cfg(target_os = "linux")]
    pub(crate) fn enabled(&self) -> bool {
        self.worker.is_some()
    }

    pub(crate) fn new(settings: Settings, output: Arc<dyn Output>) -> Self {
        let mut layer = Self {
            output,
            bitrate: settings.bitrate,
            worker: None,
        };
        layer.enable(settings.format.detail && settings.bitrate != 0);
        layer
    }

    pub(crate) fn enable(&mut self, enabled: bool) {
        if !enabled {
            if let Some(worker) = self.worker.take() {
                worker.shared.lock().stop = true;
                worker.shared.ready.notify_one();
                drop(worker.thread.join());
            }
        } else if self.worker.is_none() {
            let shared = Arc::new(Shared {
                state: Mutex::new(State::new(self.bitrate)),
                ready: Condvar::new(),
            });
            let background = shared.clone();
            let output = self.output.clone();
            if let Ok(thread) = std::thread::Builder::new()
                .name("kodosi-detail".into())
                .spawn(move || work(&background, output.as_ref()))
            {
                self.worker = Some(Worker { shared, thread });
            }
        }
    }

    pub(crate) fn set_bitrate(&mut self, bitrate: u32) {
        self.bitrate = bitrate;
        if let Some(worker) = &self.worker {
            worker.shared.lock().bitrate = bitrate;
            worker.shared.ready.notify_one();
        }
    }

    pub(crate) fn invalidate(&self) {
        if let Some(worker) = &self.worker {
            let mut state = worker.shared.lock();
            state.shown = None;
            state.reset = true;
            #[cfg(target_os = "macos")]
            {
                state.desktop = None;
                state.rounding = None;
            }
            state.stamp = STAMPS.fetch_add(1, Ordering::Relaxed);
            state.since = state.stamp;
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn reference(&self) -> Option<Original> {
        self.worker.as_ref()?.shared.lock().desktop.clone()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn captured(
        &self,
        picture: Original,
        size: (usize, usize),
        region: Option<Region>,
        changed: f64,
        mask: Option<&[u32]>,
    ) -> Option<Ticket> {
        let shared = &self.worker.as_ref()?.shared;
        let Some(size) = bounds(size.0, size.1) else {
            self.invalidate();
            return None;
        };
        let mut state = shared.lock();
        state.reset |= state.desktop.is_none() || mask.is_none();
        if !state.pixels.is_empty() {
            state.pixels = Arc::default();
        }
        state.begin(size, region);
        if !state.reset
            && let Some(mask) = mask
        {
            if state.blocks.len() != mask.len() {
                state.reset = true;
            } else {
                state.track(mask, changed, Instant::now());
            }
        }
        state.desktop = Some(picture);
        Some(Ticket {
            shared: Arc::downgrade(shared),
            stamp: state.stamp,
        })
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn pixels(
        &self,
        bytes: &[u8],
        (width, height): (usize, usize),
        stride: usize,
        region: Option<Region>,
        changed: f64,
    ) -> Option<Ticket> {
        let shared = &self.worker.as_ref()?.shared;
        let size = bounds(width, height)?;
        if stride < width * 4
            || bytes.len() < stride.checked_mul(height - 1)?.checked_add(width * 4)?
        {
            return None;
        }
        let mut state = shared.lock();
        state.capture(bytes, size, stride, region, changed);
        Some(Ticket {
            shared: Arc::downgrade(shared),
            stamp: state.stamp,
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn share(
        &self,
        pixels: &Arc<Vec<u8>>,
        (width, height): (usize, usize),
        region: Option<Region>,
        changed: f64,
    ) -> (Option<Ticket>, Option<Vec<u8>>) {
        let Some(worker) = &self.worker else {
            return (None, None);
        };
        let Some(size) = bounds(width, height) else {
            self.invalidate();
            return (None, None);
        };
        let mut state = worker.shared.lock();
        state.compare(pixels, size, width * 4, region, changed);
        // The encoder and the PNG worker read one immutable capture. Whichever
        // releases the previous picture last can recycle its allocation.
        let previous = std::mem::replace(&mut state.pixels, Arc::clone(pixels));
        let ticket = Ticket {
            shared: Arc::downgrade(&worker.shared),
            stamp: state.stamp,
        };
        (Some(ticket), Arc::into_inner(previous))
    }

    pub(crate) fn unchanged(
        &self,
        size: (usize, usize),
        region: Option<Region>,
        bytes: Option<&[u8]>,
    ) -> bool {
        self.worker.as_ref().is_some_and(|worker| {
            let state = worker.shared.lock();
            state.shown == Some(state.stamp)
                && !state.reset
                && state.size.map(usize::from) == [size.0, size.1]
                && state.region == region
                && bytes.is_none_or(|pixels| state.pixels.as_slice() == pixels)
        })
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn capture(
        &self,
        picture: Picture<'_>,
        region: Option<Region>,
        changed: f64,
    ) -> Option<Ticket> {
        self.worker.as_ref()?;
        let read = |bytes: &[u8], width, height, stride| {
            self.pixels(bytes, (width, height), stride, region, changed)
        };
        let ticket = match picture {
            Picture::Pixels {
                bgra,
                width,
                height,
            } => read(bgra, width, height, width.saturating_mul(4)),
            Picture::Surface(surface) | Picture::Pooled(surface) => read_surface(surface, read),
            Picture::Nv12(_) | Picture::Captured(_) => None,
        };
        if ticket.is_none() {
            self.invalidate();
        }
        ticket
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        self.enable(false);
    }
}

fn bounds(width: usize, height: usize) -> Option<[u16; 2]> {
    if width.min(height) < 2 || width.max(height) > 4096 || width * height > MAX_PIXELS {
        return None;
    }
    Some([
        u16::try_from(width & !1).ok()?,
        u16::try_from(height & !1).ok()?,
    ])
}

#[cfg(target_os = "macos")]
fn read_surface<T>(
    surface: &objc2_io_surface::IOSurfaceRef,
    read: impl FnOnce(&[u8], usize, usize, usize) -> Option<T>,
) -> Option<T> {
    use objc2_io_surface::IOSurfaceLockOptions;
    let (w, h, stride) = (surface.width(), surface.height(), surface.bytes_per_row());
    let length = stride.checked_mul(h)?;
    if surface.pixel_format() != u32::from_be_bytes(*b"BGRA")
        || surface.plane_count() != 0
        || length > surface.alloc_size()
        || length > isize::MAX as usize
    {
        return None;
    }
    let options = IOSurfaceLockOptions::ReadOnly;
    // SAFETY: the caller holds the BGRA surface until encode returns. The
    // slice covers only checked rows and is never kept after the unlock.
    unsafe {
        if surface.lock(options, std::ptr::null_mut()) != 0 {
            return None;
        }
        let bytes =
            std::slice::from_raw_parts(surface.base_address().cast::<u8>().as_ptr(), length);
        let result = read(bytes, w, h, stride);
        (surface.unlock(options, std::ptr::null_mut()) == 0)
            .then_some(result)
            .flatten()
    }
}

// A capture may be replaced in the encoder queue. Only the callback for
// the actual submitted picture may publish its original-color pixels.
pub(crate) fn emit(ticket: Option<&Ticket>, output: &dyn Output, mut frame: Encoded) -> bool {
    let Some((shared, stamp)) = ticket.and_then(|t| Some((t.shared.upgrade()?, t.stamp))) else {
        return output.frame(frame);
    };
    let mut state = shared.lock();
    let now = Instant::now();
    state.codec = frame.codec;
    frame.detail = state.describe(stamp, frame.kind, now);
    let described = frame.detail.is_some();
    // No tile may overtake the picture that clears its blocks.
    state.shown = None;
    state.charge(frame.payload_len(), now);
    drop(state);
    let accepted = output.frame(frame);
    let mut state = shared.lock();
    state.shown = (accepted && described).then_some(stamp);
    state.reset |= !accepted;
    shared.ready.notify_one();
    accepted
}

fn precedes(earlier: u32, later: u32) -> bool {
    later.wrapping_sub(earlier) < u32::MAX / 2
}

#[derive(Default, Clone, Copy)]
struct Block {
    // The capture whose picture still has to clear the tile that viewers show.
    clear: Option<u32>,
    due: Option<Instant>,
    moving: bool,
    edit: bool,
    #[cfg(target_os = "linux")]
    refined: bool,
}

impl Block {
    fn change(&mut self, stamp: u32, now: Instant, due: Instant) {
        *self = Self {
            clear: (self.clear.is_some() || self.due.is_none()).then_some(stamp),
            due: Some(due),
            moving: self.due.is_some_and(|at| at > now),
            edit: due - now == EDIT,
            ..Self::default()
        };
    }

    fn ready_at(&self, quiet: Option<Instant>) -> Option<Instant> {
        let due = self.due.filter(|_| self.clear.is_none())?;
        // Do not encode a shower of tiny tiles in a video. When movement
        // stops, all its blocks can be restored together at normal speed.
        Some(
            if self.moving
                && !self.edit
                && let Some(quiet) = quiet
            {
                due.max(quiet.min(due + (MOVING - SETTLE)))
            } else {
                due
            },
        )
    }
}

#[derive(Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl Rect {
    fn pixels(self, [width, height]: [u16; 2]) -> [u16; 4] {
        let [x, y, w, h] = [self.x, self.y, self.width, self.height]
            .map(|n| u16::try_from(n * BLOCK).unwrap_or(u16::MAX));
        [x, y, w.min(width - x), h.min(height - y)]
    }
}

struct State {
    stamp: u32,
    // The first capture with the present size and region.
    since: u32,
    // The last picture that left the encoder. A tile shows up on top of it.
    shown: Option<u32>,
    size: [u16; 2],
    region: Option<Region>,
    pixels: Arc<Vec<u8>>,
    #[cfg(target_os = "macos")]
    desktop: Option<Original>,
    #[cfg(target_os = "macos")]
    rounding: Option<Rounding>,
    blocks: Vec<Block>,
    reset: bool,
    codec: Codec,
    bitrate: u32,
    busy_until: Instant,
    spent: usize,
    last_motion: Option<Instant>,
    #[cfg(target_os = "linux")]
    next_region: usize,
    stop: bool,
}

impl State {
    fn new(bitrate: u32) -> Self {
        Self {
            stamp: 0,
            since: 0,
            shown: None,
            size: [0, 0],
            region: None,
            pixels: Arc::default(),
            #[cfg(target_os = "macos")]
            desktop: None,
            #[cfg(target_os = "macos")]
            rounding: None,
            blocks: Vec::new(),
            reset: true,
            codec: Codec::H264,
            bitrate,
            busy_until: Instant::now(),
            spent: 0,
            last_motion: None,
            #[cfg(target_os = "linux")]
            next_region: 0,
            stop: false,
        }
    }

    fn columns(&self) -> usize {
        usize::from(self.size[0]).div_ceil(BLOCK)
    }

    fn begin(&mut self, size: [u16; 2], region: Option<Region>) {
        self.stamp = STAMPS.fetch_add(1, Ordering::Relaxed);
        if self.size != size || self.region != region {
            self.since = self.stamp;
            self.reset = true;
        }
        self.size = size;
        self.region = region;
        if self.reset {
            #[cfg(target_os = "macos")]
            {
                self.rounding = None;
            }
            self.blocks.resize(
                self.columns() * usize::from(size[1]).div_ceil(BLOCK),
                Block::default(),
            );
        }
    }

    #[cfg(target_os = "macos")]
    fn track(&mut self, mask: &[u32], changed: f64, now: Instant) {
        // A Mac window can change its color rounding by one level across
        // hundreds of glyphs and change back a second later. Keep the
        // corrected pixels until we can check that these changes persisted.
        let faint = mask.iter().filter(|&&level| level == 1).count();
        let visible = mask.iter().filter(|&&level| level > 1).count();
        let starting = self.rounding.is_none();
        if starting
            && matches!(self.desktop, Some(Original::Screen(_)))
            && faint >= 32
            && faint * 2 < mask.len()
            && visible * 50 < mask.len()
            && let Some(before) = self.desktop.take()
        {
            self.rounding = Some(Rounding {
                before,
                until: now + Duration::from_millis(1250),
                pending: vec![0; mask.len()],
            });
        }
        let due = now
            + if changed < 0.02 || visible * 50 < mask.len() {
                EDIT
            } else {
                SETTLE
            };
        let mut changes = 0;
        for (i, (block, &level)) in self.blocks.iter_mut().zip(mask).enumerate() {
            if level == 0 {
                continue;
            }
            if let Some(rounding) = &mut self.rounding {
                let shifts = &mut rounding.pending[i];
                // Only defer the initial shift and its possible reversal, not a fade.
                if level == 1 && (*shifts == 1 || (starting && block.due.is_none())) {
                    *shifts += 1;
                    continue;
                }
                *shifts = 0;
            }
            block.change(self.stamp, now, due);
            changes += 1;
        }
        self.moved(changes, now);
    }

    #[cfg(target_os = "macos")]
    fn settle_rounding(&mut self, now: Instant) -> Option<Instant> {
        let until = self.rounding.as_ref()?.until;
        if now < until {
            return Some(until);
        }
        let check = self.rounding.take()?;
        let [width, height] = self.size.map(usize::from);
        let columns = self.columns();
        let before = check.before.surface()?;
        let after = self.desktop.as_ref()?.surface()?;
        read_surface(&before, |old, _, _, a| {
            read_surface(&after, |new, _, _, b| {
                for (i, &shifts) in check.pending.iter().enumerate() {
                    if shifts == 0 {
                        continue;
                    }
                    let x = (i % columns) * BLOCK;
                    let y = (i / columns) * BLOCK;
                    let end = (x + BLOCK).min(width) * 4;
                    if (y..(y + BLOCK).min(height)).any(|row| {
                        old.get(row * a + x * 4..row * a + end)
                            != new.get(row * b + x * 4..row * b + end)
                    }) {
                        self.blocks[i].due = Some(now);
                    }
                }
                Some(())
            })
        })?;
        None
    }

    #[cfg(any(target_os = "macos", target_os = "linux", test))]
    fn capture(
        &mut self,
        source: &[u8],
        size: [u16; 2],
        stride: usize,
        region: Option<Region>,
        changed: f64,
    ) {
        if !self.compare(source, size, stride, region, changed) {
            return;
        }
        let [w, h] = size.map(usize::from);
        let row = w * 4;
        if Arc::get_mut(&mut self.pixels).is_none() {
            self.pixels = Arc::default();
        }
        let pixels = Arc::make_mut(&mut self.pixels);
        pixels.clear();
        pixels.reserve(row * h);
        if stride == row {
            pixels.extend_from_slice(&source[..row * h]);
        } else {
            for bytes in source.chunks(stride).take(h) {
                pixels.extend_from_slice(&bytes[..row]);
            }
        }
    }

    fn compare(
        &mut self,
        source: &[u8],
        size: [u16; 2],
        stride: usize,
        region: Option<Region>,
        changed: f64,
    ) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.reset |= self.desktop.take().is_some();
        }
        self.begin(size, region);
        if self.reset {
            return true;
        }
        let columns = self.columns();
        let row = usize::from(size[0]) * 4;
        let now = Instant::now();
        let due = now + if changed < 0.02 { EDIT } else { SETTLE };
        // Compare the actual source, not a screen-space damage estimate.
        // A caret and a movie can change together without dirtying the text between them.
        let mut changes = 0;
        for (y, (old, new)) in self
            .pixels
            .chunks_exact(row)
            .zip(source.chunks(stride))
            .enumerate()
        {
            let new = &new[..row];
            if old == new {
                continue;
            }
            let offset = y / BLOCK * columns;
            for (x, (a, b)) in old.chunks(BLOCK * 4).zip(new.chunks(BLOCK * 4)).enumerate() {
                let cell = &mut self.blocks[offset + x];
                if cell.due != Some(due) && a != b {
                    cell.change(self.stamp, now, due);
                    changes += 1;
                }
            }
        }
        self.moved(changes, now);
        changes != 0
    }

    fn moved(&mut self, changes: usize, now: Instant) {
        if changes * 50 >= self.blocks.len() {
            self.last_motion = Some(now);
        }
    }

    #[cfg(target_os = "linux")]
    fn refine(&mut self, limit: usize, now: Instant) -> Vec<[u16; 4]> {
        // Improve still text inside the video while its exact pixels are
        // waiting for bandwidth. Never spend a whole frame on refinement.
        let mut areas = Vec::new();
        if self
            .last_motion
            .is_none_or(|at| now.saturating_duration_since(at) > SETTLE)
        {
            return areas;
        }
        let cols = self.columns();
        let count = self.blocks.len();
        let mut left = (count / 32).max(1);
        let mut scanned = 0;
        let ready =
            |b: &Block| !b.refined && !b.moving && b.due.is_some_and(|at| at <= now + SETTLE / 2);
        let mut at = self.next_region % count;
        while scanned < count && left != 0 && areas.len() < limit {
            let x = at % cols;
            let row = &mut self.blocks[at..at + (cols - x).min(count - scanned)];
            let Some(offset) = row.iter().position(ready) else {
                scanned += row.len();
                at = (at + row.len()) % count;
                continue;
            };
            let width = row[offset..]
                .iter()
                .take(left)
                .take_while(|b| ready(b))
                .count();
            for block in &mut row[offset..offset + width] {
                block.refined = true;
            }
            areas.push(
                Rect {
                    x: x + offset,
                    y: at / cols,
                    width,
                    height: 1,
                }
                .pixels(self.size),
            );
            scanned += offset + width;
            at = (at + offset + width) % count;
            left -= width;
        }
        self.next_region = at;
        areas
    }

    fn describe(&mut self, stamp: u32, kind: FrameKind, now: Instant) -> Option<Update> {
        let columns = self.columns();
        let mut areas: Vec<Rect> = Vec::new();
        if !self.reset && kind == FrameKind::Delta {
            for (y, row) in self.blocks.chunks_mut(columns).enumerate() {
                let mut x = 0;
                while let Some(start) = row[x..].iter().position(|b| b.clear.is_some()) {
                    x += start;
                    let width = row[x..].iter().take_while(|b| b.clear.is_some()).count();
                    // Capture can run ahead of an asynchronous encoder. Clear
                    // the union of edits now and again with their own picture.
                    for b in &mut row[x..x + width] {
                        b.clear = b.clear.filter(|&edit| !precedes(edit, stamp));
                    }
                    if let Some(area) = areas
                        .iter_mut()
                        .rev()
                        .find(|r| r.x == x && r.width == width && r.y + r.height == y)
                    {
                        area.height += 1;
                    } else {
                        areas.push(Rect {
                            x,
                            y,
                            width,
                            height: 1,
                        });
                    }
                    x += width;
                    if areas.len() > 128 {
                        self.reset = true;
                        break;
                    }
                }
                if self.reset {
                    break;
                }
            }
        }
        if self.reset || kind != FrameKind::Delta {
            #[cfg(target_os = "macos")]
            {
                self.rounding = None;
            }
            if !precedes(self.since, stamp) {
                self.reset = true;
                return None;
            }
            self.blocks.fill(Block {
                due: Some(now + SETTLE),
                ..Block::default()
            });
            self.last_motion = None;
            self.spent = 0;
            self.reset = false;
            Some(Update::reset(stamp, self.size))
        } else {
            if !areas.is_empty() {
                self.spent = 0;
            }
            let rects: Vec<_> = areas.iter().map(|r| r.pixels(self.size)).collect();
            Some(Update::clear(stamp, self.size, &rects))
        }
    }

    fn charge(&mut self, bytes: usize, now: Instant) {
        self.busy_until = self.busy_until.max(now)
            + Duration::from_secs_f64(bytes as f64 * 8.0 / f64::from(self.bitrate.max(8_000)));
    }

    fn next(&mut self, now: Instant) -> Result<Rect, Option<Instant>> {
        if self.reset || self.shown.is_none() || self.spent >= MAX_REFRESH {
            return Err(None);
        }
        let quiet = self.last_motion.map(|at| at + SETTLE);
        #[cfg(target_os = "macos")]
        let mut wake = self.settle_rounding(now);
        #[cfg(not(target_os = "macos"))]
        let mut wake = None;
        let mut waiting = None;
        for (i, block) in self.blocks.iter().enumerate() {
            let Some(due) = block.ready_at(quiet) else {
                continue;
            };
            let ready = due.max(self.busy_until);
            if ready > now {
                wake = Some(ready.min(wake.unwrap_or(ready)));
            } else if block.edit {
                return Ok(self.area(i, now, quiet));
            } else if waiting.is_none() {
                let area = self.area(i, now, quiet);
                // Let isolated blocks join a larger patch, but never require a
                // neighboring animation to stop before a still label can settle.
                if area.width * area.height < 8
                    && let Some(at) = quiet.map(|at| at.min(due + MOVING)).filter(|at| *at > now)
                {
                    wake = Some(at.min(wake.unwrap_or(at)));
                } else {
                    waiting = Some(area);
                }
            }
        }
        waiting.ok_or(wake)
    }

    fn area(&self, first: usize, now: Instant, quiet: Option<Instant>) -> Rect {
        let columns = self.columns();
        let ready = |block: &Block| {
            block.edit == self.blocks[first].edit
                && block.ready_at(quiet).is_some_and(|at| at <= now)
        };
        let max_blocks = MAX_TILE_PIXELS / (BLOCK * BLOCK);
        let x = first % columns;
        let width = self.blocks[first..]
            .iter()
            .take((columns - x).min(max_blocks))
            .take_while(|b| ready(b))
            .count();
        let height = self.blocks[first..]
            .chunks(columns)
            .take(max_blocks / width)
            .take_while(|row| row.len() >= width && row[..width].iter().all(ready))
            .count();
        Rect {
            x,
            y: first / columns,
            width,
            height,
        }
    }

    fn copy(&self, area: Rect) -> Option<Vec<u8>> {
        let [x, y, w, h] = area.pixels(self.size).map(usize::from);
        let extract = |data: &[u8], stride: usize| {
            let mut bgra = Vec::with_capacity(w * h * 4);
            for row in y..y + h {
                let at = row * stride + x * 4;
                bgra.extend_from_slice(data.get(at..at + w * 4)?);
            }
            Some(bgra)
        };
        #[cfg(target_os = "macos")]
        if let Some(desktop) = &self.desktop {
            let surface = desktop.surface()?;
            return read_surface(&surface, |data, _, _, stride| extract(data, stride));
        }
        extract(&self.pixels, usize::from(self.size[0]) * 4)
    }
}

fn png(bgra: &[u8], w: u16, h: u16) -> Option<Vec<u8>> {
    let mut rgb = Vec::with_capacity(bgra.len() / 4 * 3);
    for pixel in bgra.chunks_exact(4) {
        rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
    }
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, w.into(), h.into());
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    // Deflate's dictionary preserves runs of repeated glyphs across rows.
    // The fast Huffman-only mode can send even a solid background verbatim.
    encoder.set_deflate_compression(png::DeflateCompression::Level(3));
    encoder.set_filter(png::Filter::NoFilter);
    encoder.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use stream::{
        detail::Coverage,
        viewer::{Frame, Pictures},
    };

    fn tile(stamp: u32, x: u16) -> Update {
        let png = png(&[23, 81, 176, 255].repeat(16 * 16), 16, 16).unwrap();
        Update::tile(stamp, [48, 16], [x, 0, 16, 16], &png).unwrap()
    }

    #[test]
    fn a_slow_initial_key_does_not_lose_the_remaining_tiles_of_a_static_page() {
        let start = Instant::now();
        let mut flow = stream::Flow::new();
        flow.seat("writer", false, false, start);
        flow.seat("observer", false, false, start);
        flow.rate("observer", 1_000_000, Some("writer"), start);
        flow.frame(1, FrameKind::Key, None, 50_000, start, |_| 0);
        flow.ack("writer", 1, start + Duration::from_millis(60));
        let now = start + Duration::from_millis(400);
        let writer = Pictures::default();
        let observer = Pictures::default();
        let patch = tile(1, 0);
        let image = Encoded {
            codec: Codec::H264,
            kind: FrameKind::Delta,
            region: None,
            mark: None,
            detail: Some(patch.clone()),
            data: Bytes::new(),
        };
        flow.broadcast(
            1,
            image,
            now,
            |_| 0,
            |name, _, bytes| {
                if name == "writer" {
                    writer.push(bytes)
                } else {
                    observer.push(bytes)
                }
            },
        );
        assert_eq!(writer.take().as_ref(), Some(patch.bytes()));
        assert_ne!(flow.detail_rate("writer", now), 0);
        assert_eq!(flow.detail_rate("observer", now), 0);
        flow.ack("observer", 1, now);
        assert_eq!(observer.take().as_ref(), Some(patch.bytes()));
    }

    #[test]
    fn coalesced_captures_invalidate_every_edited_block_even_with_full_frame_damage_hints() {
        let mut state = State::new(8_000_000);
        let mut image = vec![0; 48 * 16 * 4];
        let size = [48, 16];
        let now = Instant::now();
        state.capture(&image, size, 48 * 4, None, 1.0);
        let mut coverage = Coverage::empty();
        coverage.show(state.describe(state.stamp, FrameKind::Key, now).as_ref());
        let [left, middle, right] = [0, 16, 32].map(|x| tile(state.stamp, x));
        state.blocks.fill(Block::default());
        image[0] = 70;
        state.capture(&image, size, 48 * 4, None, 1.0);
        let submitting = state.stamp;
        image[47 * 4] = 99;
        state.capture(&image, size, 48 * 4, None, 1.0);
        for stamp in [submitting, state.stamp] {
            coverage.show(state.describe(stamp, FrameKind::Delta, now).as_ref());
            assert!(coverage.display(&left).is_none());
            assert_eq!(coverage.display(&middle).as_ref(), Some(middle.bytes()));
            assert!(coverage.display(&right).is_none());
        }
    }

    #[test]
    fn a_delayed_tile_can_follow_motion_but_not_an_overlapping_edit_reset_or_resize() {
        let mut view = Coverage::empty();
        let old = tile(u32::MAX, 0);
        let neighbor = tile(u32::MAX, 16);
        assert!(view.display(&old).is_none());
        view.show(Some(&Update::reset(u32::MAX, [48, 16])));
        assert_eq!(view.display(&old).as_ref(), Some(old.bytes()));
        assert!(view.display(&tile(1, 0)).is_none());
        view.show(Some(&Update::clear(0, [48, 16], &[[15, 0, 1, 16]])));
        assert!(view.display(&old).is_none());
        assert_eq!(view.display(&neighbor).as_ref(), Some(neighbor.bytes()));
        view.show(Some(&Update::reset(1, [48, 16])));
        assert!(view.display(&neighbor).is_none());
        view.show(Some(&Update::reset(2, [32, 16])));
        assert!(view.display(&tile(2, 0)).is_none());
        view.show(None);
        assert!(view.display(&tile(3, 0)).is_none());
    }

    #[test]
    fn a_delayed_strip_restores_only_pixels_untouched_by_a_newer_edit() {
        let size = [48, 32];
        let png = png(&[21, 62, 113, 255].repeat(40 * 20), 40, 20).unwrap();
        let strip = Update::tile(16, size, [4, 8, 40, 20], &png).unwrap();
        let mut view = Coverage::empty();
        view.show(Some(&Update::reset(16, size)));
        view.show(Some(&Update::clear(17, size, &[[16, 0, 16, 16]])));
        let visible = view.display(&strip).unwrap();
        assert!(
            Update::decode(visible.clone()).is_none(),
            "a peer cannot choose the clip"
        );
        assert_eq!(visible[1], 3);
        let numbers: Vec<_> = visible[18..44]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes)
            .collect();
        assert_eq!(numbers, [3, 0, 0, 12, 8, 28, 0, 12, 8, 0, 8, 40, 12]);
        assert_eq!(&visible[44..], &png);
        view.show(Some(&Update::reset(18, size)));
        assert!(view.display(&strip).is_none());
    }

    #[test]
    fn a_slow_viewer_cannot_block_video_or_resurrect_a_retired_picture() {
        let [first, changed, last] = [0, 16, 32].map(|x| tile(8, x));
        let queue = Pictures::default();
        for patch in [&first, &changed, &last] {
            assert!(queue.push(patch.bytes().clone()));
        }
        assert_eq!(queue.take().as_ref(), Some(first.bytes()));
        assert_eq!(queue.queued(), 0);
        assert!(queue.take().is_none());
        let frame = Frame {
            id: 9,
            codec: Codec::Hevc,
            kind: FrameKind::Delta,
            region: None,
            detail: Some(Update::clear(9, [48, 16], &[[16, 0, 16, 16]])),
            data: Bytes::from_static(b"\0\0\0\x01\x02"),
        }
        .encode();
        assert!(queue.push(frame.clone()));
        assert_eq!(queue.take(), Some(frame));
        assert!(!queue.received(changed.receipt().unwrap(), 0, Instant::now()));
        assert!(queue.take().is_none());
        assert!(queue.received(first.receipt().unwrap(), 0, Instant::now()));
        assert_eq!(queue.take().as_ref(), Some(last.bytes()));
        assert!(queue.push(changed.bytes().clone()));
        queue.retire();
        assert!(!queue.received(last.receipt().unwrap(), 0, Instant::now()));
        assert!(queue.take().is_none());
    }

    #[test]
    fn a_malformed_update_cannot_expand_the_texture_or_be_passed_as_video() {
        let valid = tile(11, 16);
        let mut extent = valid.bytes().to_vec();
        extent[10..12].copy_from_slice(&47u16.to_be_bytes());
        assert!(Update::decode(extent.into()).is_none());
        let mut mismatch = valid.bytes().to_vec();
        mismatch[34..38].copy_from_slice(&4096u32.to_be_bytes());
        assert!(Update::decode(mismatch.into()).is_none());
        assert!(Update::decode(valid.bytes().slice(..17)).is_none());
        let mut data = Vec::new();
        valid.write(&mut data);
        data.push(1);
        assert!(Encoded::read_payload(data.into(), true).is_none());
    }
}

fn work(shared: &Shared, output: &dyn Output) {
    let mut state = shared.lock();
    let mut refusals = 0;
    while !state.stop {
        let now = Instant::now();
        let mut area = match state.next(now) {
            Ok(area) => area,
            Err(at) => {
                state = if let Some(at) = at {
                    shared
                        .ready
                        .wait_timeout(state, at.saturating_duration_since(now))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                } else {
                    shared
                        .ready
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner)
                };
                continue;
            }
        };
        let size = state.size;
        // Limit a burst to about one video frame of wire time, and to a part
        // of one beside motion. Compression runs without the capture lock and
        // never blocks a new submission.
        let moving = state
            .last_motion
            .is_some_and(|at| now.saturating_duration_since(at) < SETTLE);
        let share = if moving { 1600 } else { 400 };
        let budget = (state.bitrate as usize / share).clamp(2048, 32_768);
        let Some(mut pixels) = state.copy(area) else {
            state.shown = None;
            state.reset = true;
            continue;
        };
        drop(state);
        let mut rect = area.pixels(size);
        let mut data = png(&pixels, rect[2], rect[3]);
        if pixels.len() > 32_768 && data.as_ref().is_some_and(|p| p.len() > pixels.len() / 2) {
            // Leave high-entropy content such as a photograph to the video.
            data = None;
        }
        while data.as_ref().is_some_and(|p| p.len() > budget) && (area.width > 1 || area.height > 1)
        {
            let stride = usize::from(rect[2]) * 4;
            if area.height > 1 {
                area.height /= 2;
                pixels.truncate(area.height * BLOCK * stride);
            } else {
                area.width /= 2;
                let kept = area.width * BLOCK * 4;
                for y in 1..usize::from(rect[3]) {
                    pixels.copy_within(y * stride..y * stride + kept, y * kept);
                }
                pixels.truncate(kept * usize::from(rect[3]));
            }
            rect = area.pixels(size);
            data = png(&pixels, rect[2], rect[3]);
        }
        state = shared.lock();
        while state.shown.is_none() && !state.reset && !state.stop {
            state = shared
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let Some(stamp) = state
            .shown
            .filter(|_| !state.reset && !state.stop && state.size == size)
        else {
            continue;
        };
        let columns = state.columns();
        let rows = || {
            (area.y..area.y + area.height).map(|y| {
                let start = y * columns + area.x;
                start..start + area.width
            })
        };
        // A different part of the picture can keep moving during compression.
        if rows().any(|row| {
            state.blocks[row]
                .iter()
                .any(|b| b.due.is_none_or(|at| at > now))
        }) {
            continue;
        }
        let tile = data
            .filter(|bytes| bytes.len() + state.spent <= MAX_REFRESH)
            .and_then(|png| Update::tile(stamp, size, rect, &png));
        // While output is unlocked, a capture must invalidate this tile even
        // if the callback has not yet reported whether it accepted it.
        for row in rows() {
            state.blocks[row].fill(Block::default());
        }
        if let Some(tile) = tile {
            let bytes = tile.bytes().len();
            let frame = Encoded {
                codec: state.codec,
                kind: FrameKind::Delta,
                mark: None,
                region: None,
                detail: Some(tile),
                data: Bytes::new(),
            };
            drop(state);
            let accepted = output.frame(frame);
            state = shared.lock();
            if accepted {
                refusals = 0;
                state.charge(bytes, Instant::now());
                state.spent += bytes;
            } else if state.size == size && !state.reset {
                refusals += 1;
                let retry = Instant::now() + retry_after(refusals);
                state.busy_until = state.busy_until.max(retry);
                for row in rows() {
                    for block in &mut state.blocks[row] {
                        block.due.get_or_insert(retry);
                    }
                }
            }
        }
    }
}
