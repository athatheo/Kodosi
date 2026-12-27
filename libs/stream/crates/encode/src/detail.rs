mod state;

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak, atomic::Ordering},
    thread::JoinHandle,
    time::Instant,
};

use bytes::Bytes;
use stream::{
    Encoded, FrameKind, Region,
    detail::{BLOCK, MAX_PIXELS, MAX_REFRESH, Update},
};

use self::state::{Block, Rect, SETTLE, STAMPS, State};
use crate::{Output, Settings, retry_after};
#[cfg(target_os = "macos")]
use crate::{Picture, videotoolbox::Original};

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
        crate::bgra_row(width, height, stride, bytes.len())?;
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
    // SAFETY: the caller holds the BGRA surface until encode returns. The slice
    // covers only checked rows and expires at unlock.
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

pub(crate) fn emit(ticket: Option<&Ticket>, output: &dyn Output, mut frame: Encoded) -> bool {
    let Some((shared, stamp)) = ticket.and_then(|t| Some((t.shared.upgrade()?, t.stamp))) else {
        return output.frame(frame);
    };
    let mut state = shared.lock();
    let now = Instant::now();
    state.codec = frame.codec;
    frame.detail = state.describe(stamp, frame.kind, now);
    let described = frame.detail.is_some();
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

fn png(bgra: &[u8], w: u16, h: u16) -> Option<Vec<u8>> {
    let mut rgb = Vec::with_capacity(bgra.len() / 4 * 3);
    for pixel in bgra.chunks_exact(4) {
        rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
    }
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, w.into(), h.into());
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_deflate_compression(png::DeflateCompression::Level(3));
    encoder.set_filter(png::Filter::NoFilter);
    encoder.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(data)
}

/// The picture of an area. As long as it is over the budget, half of the area waits for later. One
/// that hardly gets smaller by packing has none.
fn packed(
    mut area: Rect,
    size: [u16; 2],
    mut pixels: Vec<u8>,
    budget: usize,
) -> (Rect, Option<Vec<u8>>) {
    let mut rect = area.pixels(size);
    let mut data = png(&pixels, rect[2], rect[3]);
    if pixels.len() > 32_768 && data.as_ref().is_some_and(|p| p.len() > pixels.len() / 2) {
        return (area, None);
    }
    while data.as_ref().is_some_and(|p| p.len() > budget) && (area.width > 1 || area.height > 1) {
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
    (area, data)
}

fn work(shared: &Shared, output: &dyn Output) {
    let mut state = shared.lock();
    let mut refusals = 0;
    while !state.stop {
        let now = Instant::now();
        let area = match state.next(now) {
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
        let moving = state
            .last_motion
            .is_some_and(|at| now.saturating_duration_since(at) < SETTLE);
        let share = if moving { 1600 } else { 400 };
        let budget = (state.bitrate as usize / share).clamp(2048, 32_768);
        let Some(pixels) = state.copy(area) else {
            state.shown = None;
            state.reset = true;
            continue;
        };
        drop(state);
        let (area, data) = packed(area, size, pixels, budget);
        let rect = area.pixels(size);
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
        for row in rows() {
            state.blocks[row].fill(Block::default());
        }
        if let Some(tile) = tile {
            let bytes = tile.bytes().len();
            let frame = Encoded {
                codec: state.codec,
                kind: FrameKind::Delta,
                size,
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

#[cfg(test)]
mod tests {
    use stream::{
        Codec,
        detail::{Change, Coverage, Display},
    };

    use super::*;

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
        let change = Change::Exact {
            area: [4, 8, 40, 20],
            parts: vec![[0, 0, 12, 8], [28, 0, 12, 8], [0, 8, 40, 12]],
            png: &png,
        };
        assert_eq!(Display::read(&visible), Some(Display { size, change }));
        assert!(
            Display::read(&visible[..43]).is_none(),
            "a clip is missing its end"
        );
        view.show(Some(&Update::reset(18, size)));
        assert!(view.display(&strip).is_none());
    }

    #[test]
    fn a_malformed_update_cannot_expand_the_texture_or_be_passed_as_video() {
        let png = png(&[23, 81, 176, 255].repeat(16 * 16), 16, 16).unwrap();
        let valid = Update::tile(11, [48, 16], [16, 0, 16, 16], &png).unwrap();
        let mut extent = valid.bytes().to_vec();
        extent[10..12].copy_from_slice(&47u16.to_be_bytes());
        assert!(Update::decode(extent.into()).is_none());
        let mut mismatch = valid.bytes().to_vec();
        mismatch[34..38].copy_from_slice(&4096u32.to_be_bytes());
        assert!(Update::decode(mismatch.into()).is_none());
        assert!(Update::decode(valid.bytes().slice(..17)).is_none());
        let video = Encoded {
            codec: Codec::H264,
            kind: FrameKind::Delta,
            size: [48, 16],
            mark: None,
            region: None,
            detail: Some(valid),
            data: Bytes::from_static(&[1]),
        };
        let mut message = Vec::new();
        video.write(0, &mut message);
        assert!(Encoded::read(message.into()).is_none());
    }
}
