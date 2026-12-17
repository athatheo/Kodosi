use crate::common::Frames;
use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::Entry},
    os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd},
    ptr::NonNull,
    rc::Rc,
    sync::Arc,
    thread::JoinHandle,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use fast_image_resize::Resizer;
use pipewire::{
    self as pw,
    spa::{
        self,
        param::{
            ParamType,
            format::{FormatProperties, MediaSubtype, MediaType},
            video::{VideoFormat, VideoInfoRaw},
        },
        pod::{ChoiceValue, Object, Pod, Property, PropertyFlags, Value, serialize::PodSerializer},
        sys as spa_sys,
        utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes},
    },
    stream::{StreamFlags, StreamRc, StreamState},
    sys as pw_sys,
};
use screen::link::{self, CursorCache, FromHelper, Pointer, Shape};
use stream::Region;
use stream_encode::{Crop, Dmabuf, Imported, Picture};
use tokio::sync::{mpsc, watch};

use super::{
    frames::{self, LARGEST_POINTER},
    hand::Hand,
    session::Event,
};
use crate::common::png;

const FRAME_RATE: u32 = 60;
const DAMAGE_RECTANGLES: i32 = 16;
const LINEAR: u64 = 0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Wanted {
    pub(super) node: u32,
    pub(super) origin: (f64, f64),
    pub(super) logical: (f64, f64),
    pub(super) stream: Option<(u32, u32)>,
    pub(super) region: Option<Region>,
    pub(super) width: u32,
    pub(super) height: u32,
}

pub(super) struct Video {
    orders: pw::channel::Sender<Order>,
    pointer: tokio::task::JoinHandle<()>,
    thread: Option<JoinHandle<()>>,
}

enum Order {
    Show(Wanted, Arc<Frames>),
    /// `KWin` sometimes sends no frame when only the pointer moves.
    Point((f64, f64)),
    Redraw,
    Hide,
    Quit,
}

impl Video {
    pub(super) fn open(
        remote: OwnedFd,
        say: mpsc::Sender<Bytes>,
        events: mpsc::UnboundedSender<Event>,
        hand: Arc<Hand>,
    ) -> Option<Self> {
        let (orders, taken) = pw::channel::channel();
        let (pointer, changes) = watch::channel(None);
        let thread = std::thread::Builder::new()
            .name("kodosi-screen-video".to_owned())
            .spawn(move || work(remote, taken, pointer, &events, &hand))
            .ok()?;
        Some(Self {
            orders,
            pointer: tokio::spawn(send_pointer(changes, say)),
            thread: Some(thread),
        })
    }

    pub(super) fn show(&self, wanted: Wanted, frames: Arc<Frames>) {
        drop(self.orders.send(Order::Show(wanted, frames)));
    }

    pub(super) fn point(&self, at: (f64, f64)) {
        drop(self.orders.send(Order::Point(at)));
    }

    pub(super) fn redraw(&self) {
        drop(self.orders.send(Order::Redraw));
    }

    pub(super) fn hide(&self) {
        drop(self.orders.send(Order::Hide));
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.pointer.abort();
        drop(self.orders.send(Order::Quit));
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

fn work(
    remote: OwnedFd,
    taken: pw::channel::Receiver<Order>,
    pointer: watch::Sender<Option<Position>>,
    events: &mpsc::UnboundedSender<Event>,
    hand: &Arc<Hand>,
) {
    let failed = |problem: &str| drop(events.send(Event::Disconnected(problem.to_owned())));
    pw::init();
    let Ok(main) = pw::main_loop::MainLoopRc::new(None) else {
        failed("PipeWire did not start");
        return;
    };
    let Ok(context) = pw::context::ContextRc::new(&main, None) else {
        failed("PipeWire did not start");
        return;
    };
    let Ok(core) = context.connect_fd_rc(remote, None) else {
        failed("PipeWire did not connect");
        return;
    };
    let ended = core
        .add_listener_local()
        .error({
            let (main, events) = (main.clone(), events.clone());
            move |id, _, _, problem| {
                if id == pw::core::PW_ID_CORE {
                    drop(events.send(Event::Disconnected(problem.to_owned())));
                    main.quit();
                }
            }
        })
        .register();
    let shown: Rc<RefCell<Option<Shown>>> = Rc::default();
    let orders = taken.attach(main.loop_(), {
        let (main, core, shown, events, hand) = (
            main.clone(),
            core.clone(),
            Rc::clone(&shown),
            events.clone(),
            Arc::clone(hand),
        );
        move |order| match order {
            Order::Show(wanted, frames) => {
                let mut current = shown.borrow_mut();
                if let Some(current) = current.as_ref().filter(|now| now.node == wanted.node) {
                    current.want(wanted, frames);
                    return;
                }
                *current = None;
                let pointing = Pointing::new(pointer.clone(), frames.generation, Arc::clone(&hand));
                let generation = frames.generation;
                match Shown::start(&core, wanted, frames, pointing, events.clone()) {
                    Ok(started) => *current = Some(started),
                    Err(problem) => drop(events.send(Event::Failed(generation, problem))),
                }
            }
            Order::Point(at) => {
                if let Some(current) = shown.borrow().as_ref() {
                    current.drawing.borrow_mut().pointer.place(at);
                }
            }
            Order::Redraw => {
                if let Some(current) = shown.borrow().as_ref() {
                    current.change(Drawing::redraw);
                }
            }
            Order::Hide => *shown.borrow_mut() = None,
            Order::Quit => {
                *shown.borrow_mut() = None;
                main.quit();
            }
        }
    });
    main.run();
    // PipeWire needs each stream dropped before its core and each listener before its object.
    shown.borrow_mut().take();
    drop(orders);
    drop(ended);
    drop(core);
}

struct Shown {
    node: u32,
    drawing: Rc<RefCell<Drawing>>,
    _listener: pw::stream::StreamListener<Rc<RefCell<Drawing>>>,
    stream: StreamRc,
}

impl Shown {
    fn start(
        core: &pw::core::CoreRc,
        wanted: Wanted,
        frames: Arc<Frames>,
        pointing: Pointing,
        events: mpsc::UnboundedSender<Event>,
    ) -> Result<Self, String> {
        let stream = StreamRc::new(
            core.clone(),
            "kodosi-screen",
            pw::properties::properties! {
                *pw::keys::MEDIA_TYPE => "Video",
                *pw::keys::MEDIA_CATEGORY => "Capture",
                *pw::keys::MEDIA_ROLE => "Screen",
            },
        )
        .map_err(|error| error.to_string())?;
        let imports = frames.imports();
        let drawing = Rc::new(RefCell::new(Drawing::new(wanted, frames, pointing, events)));
        let listener = stream
            .add_local_listener_with_user_data(Rc::clone(&drawing))
            .state_changed(|_, drawing, _, state| {
                if let StreamState::Error(problem) = state {
                    drawing.borrow().failed(&problem);
                }
            })
            .param_changed(|stream, drawing, id, param| {
                if id == ParamType::Format.as_raw() {
                    drawing.borrow_mut().negotiated(stream, param);
                }
            })
            .remove_buffer(|_, drawing, buffer| drawing.borrow_mut().removed(buffer))
            .process(|stream, drawing| {
                let copies = drawing.try_borrow_mut().is_ok_and(|mut drawing| {
                    drawing.take(stream);
                    drawing.take_copy_request()
                });
                if copies {
                    request_copies(stream, drawing);
                }
            })
            .register()
            .map_err(|error| error.to_string())?;
        let params: Vec<_> = Self::formats(imports).chain(metas()).collect();
        let mut params: Vec<&Pod> = params
            .iter()
            .filter_map(|param| Pod::from_bytes(param))
            .collect();
        stream
            .connect(
                spa::utils::Direction::Input,
                Some(wanted.node),
                StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
                &mut params,
            )
            .map_err(|error| error.to_string())?;
        Ok(Self {
            node: wanted.node,
            drawing,
            _listener: listener,
            stream,
        })
    }

    fn want(&self, wanted: Wanted, frames: Arc<Frames>) {
        if self.change(|drawing| drawing.want(wanted, frames)) {
            // PipeWire can call negotiated synchronously. Keep the working copy path on failure.
            let bytes: Vec<_> = Self::formats(true).collect();
            let mut params: Vec<_> = bytes
                .iter()
                .filter_map(|data| Pod::from_bytes(data))
                .collect();
            if self.stream.update_params(&mut params).is_err() {
                self.drawing.borrow_mut().transfer = Transfer::Copies;
            }
        }
    }

    fn formats(imports: bool) -> impl Iterator<Item = Vec<u8>> {
        imports
            .then(|| format(Some(LINEAR)))
            .into_iter()
            .chain([format(None)])
            .flatten()
    }

    fn change<T>(&self, change: impl FnOnce(&mut Drawing) -> T) -> T {
        let (result, copies) = {
            let mut drawing = self.drawing.borrow_mut();
            let result = change(&mut drawing);
            (result, drawing.take_copy_request())
        };
        if copies {
            request_copies(&self.stream, &self.drawing);
        }
        result
    }
}

fn request_copies(stream: &pw::stream::Stream, drawing: &RefCell<Drawing>) {
    // Updating parameters can synchronously call back into the drawing.
    let bytes = format(None);
    if let Some(param) = bytes.as_deref().and_then(Pod::from_bytes)
        && stream.update_params(&mut [param]).is_ok()
    {
        return;
    }
    drawing
        .borrow()
        .failed("PipeWire could not switch to shared memory");
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.drawing.borrow_mut().release(&self.stream);
        drop(self.stream.disconnect());
    }
}

#[derive(Debug, Clone, Copy)]
struct Format {
    width: u32,
    height: u32,
    red_first: bool,
    linear: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Import,
    RequestCopies,
    Copies,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Plane {
    fd: RawFd,
    offset: u32,
    pitch: u32,
}

struct Drawing {
    wanted: Wanted,
    frames: Arc<Frames>,
    events: mpsc::UnboundedSender<Event>,
    format: Option<Format>,
    first: Option<(u32, u32)>,
    scale: f64,
    held: Option<NonNull<pw_sys::pw_buffer>>,
    imported: HashMap<NonNull<pw_sys::pw_buffer>, (Plane, Imported)>,
    transfer: Transfer,
    resizer: Resizer,
    scaled: Vec<u8>,
    fresh: bool,
    pointer: Pointing,
}

impl Drawing {
    fn new(
        wanted: Wanted,
        frames: Arc<Frames>,
        pointer: Pointing,
        events: mpsc::UnboundedSender<Event>,
    ) -> Self {
        Self {
            wanted,
            frames,
            events,
            format: None,
            first: None,
            scale: 1.0,
            held: None,
            imported: HashMap::new(),
            transfer: Transfer::Import,
            resizer: Resizer::new(),
            scaled: Vec::new(),
            fresh: true,
            pointer,
        }
    }

    fn failed(&self, problem: &str) {
        drop(
            self.events
                .send(Event::Failed(self.frames.generation, problem.to_owned())),
        );
    }

    fn want(&mut self, wanted: Wanted, frames: Arc<Frames>) -> bool {
        let native = |view: Wanted| {
            view.region.is_none() && view.stream.or(self.first) == Some((view.width, view.height))
        };
        let imports = self.transfer == Transfer::Copies
            && !native(self.wanted)
            && native(wanted)
            && frames.imports();
        if !Arc::ptr_eq(&self.frames, &frames) {
            self.imported.clear();
            self.pointer.latest.send_replace(None);
            self.pointer.generation = frames.generation;
        }
        self.wanted = wanted;
        self.frames = frames;
        self.redraw();
        if imports {
            self.transfer = Transfer::Import;
        }
        imports
    }

    fn redraw(&mut self) {
        self.fresh = true;
        self.draw(1.0);
    }

    fn take_copy_request(&mut self) -> bool {
        if self.transfer != Transfer::RequestCopies {
            return false;
        }
        self.transfer = Transfer::Copies;
        true
    }

    fn release(&mut self, stream: &pw::stream::Stream) {
        if let Some(held) = self.held.take() {
            // SAFETY: this buffer is still dequeued from this stream.
            unsafe { stream.queue_raw_buffer(held.as_ptr()) };
        }
    }

    fn negotiated(&mut self, stream: &pw::stream::Stream, param: Option<&Pod>) {
        self.release(stream);
        self.imported.clear();
        self.format = None;
        let Some(param) = param else {
            return;
        };
        let mut info = VideoInfoRaw::new();
        if info.parse(param).is_err() {
            return;
        }
        let red_first = match info.format() {
            VideoFormat::BGRx | VideoFormat::BGRA => false,
            VideoFormat::RGBx | VideoFormat::RGBA => true,
            _ => {
                self.failed("the display's stream has a format that the helper does not take");
                return;
            }
        };
        let size = info.size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.format = Some(Format {
            width: size.width,
            height: size.height,
            red_first,
            linear: modifier(param, &info) == Some(LINEAR),
        });
        self.first.get_or_insert((size.width, size.height));
        self.fresh = true;
        drop(self.events.send(Event::Sized {
            node: self.wanted.node,
            pixels: (size.width, size.height),
        }));
    }

    fn fits(&self, format: Format) -> bool {
        let size = (format.width, format.height);
        self.wanted
            .stream
            .map_or_else(|| self.first == Some(size), |stream| stream == size)
    }

    fn removed(&mut self, buffer: *mut pw_sys::pw_buffer) {
        if self.held.is_some_and(|held| held.as_ptr() == buffer) {
            self.held = None;
        }
        if let Some(buffer) = NonNull::new(buffer) {
            self.imported.remove(&buffer);
        }
    }

    fn take(&mut self, stream: &pw::stream::Stream) {
        let mut newest = None;
        let mut changed = None;
        loop {
            // SAFETY: the stream is valid during its callback.
            let buffer = unsafe { pw_sys::pw_stream_dequeue_buffer(stream.as_raw_ptr()) };
            let Some(buffer) = NonNull::new(buffer) else {
                break;
            };
            let scale = self.pixels_per_point();
            // SAFETY: `buffer` is dequeued, and `lent` is not used after `buffer` is queued back.
            let lent = unsafe { Lent::of(buffer) };
            if !self.frames.showing() {
                // SAFETY: `buffer` was just dequeued and is no longer used.
                unsafe { stream.queue_raw_buffer(buffer.as_ptr()) };
                continue;
            }
            self.pointer.look(&lent, scale, self.wanted.origin);
            if let Some(format) = self.format
                && let Some(image) = lent.video(format)
            {
                if self.fresh || matches!(image, Image::Black | Image::NeedsCopy) {
                    changed = Some(1.0);
                } else if changed != Some(1.0)
                    && let Some(area) = lent.changed(
                        format,
                        self.crop(format).0,
                        (self.wanted.width, self.wanted.height),
                    )
                {
                    changed = Some((changed.unwrap_or_default() + area).min(1.0));
                }
                if let Some(older) = newest.replace(buffer) {
                    // SAFETY: `older` was dequeued from `stream` and has not been queued back.
                    unsafe { stream.queue_raw_buffer(older.as_ptr()) };
                }
            } else {
                // SAFETY: `buffer` was dequeued from `stream` and has not been queued back.
                unsafe { stream.queue_raw_buffer(buffer.as_ptr()) };
            }
        }
        let Some(newest) = newest else {
            return;
        };
        self.release(stream);
        self.held = Some(newest);
        if let Some(changed) = changed {
            self.draw(changed);
        }
    }

    fn pixels_per_point(&mut self) -> f64 {
        if let Some(format) = self.format.filter(|format| self.fits(*format)) {
            self.scale = f64::from(format.width) / self.wanted.logical.0.max(1.0);
        }
        self.scale
    }

    fn draw(&mut self, changed: f64) {
        if !self.frames.showing() {
            return;
        }
        let (Some(held), Some(format)) = (self.held, self.format) else {
            return;
        };
        if !self.fits(format) {
            return;
        }
        // SAFETY: `held` stays dequeued while `lent` is in use.
        let lent = unsafe { Lent::of(held) };
        let Some(video) = lent.video(format) else {
            return;
        };
        self.fresh = matches!(video, Image::Black);
        let (crop, region) = self.crop(format);
        let target = (self.wanted.width, self.wanted.height);
        let (width, height) = (target.0 as usize, target.1 as usize);
        let bgra = match video {
            Image::Dma(buffer)
                if self.transfer == Transfer::Import
                    && self.draw_imported(held, &buffer, crop, region, changed) =>
            {
                return;
            }
            Image::Dma(_) | Image::NeedsCopy => {
                if self.transfer == Transfer::Import {
                    self.imported.clear();
                    self.transfer = Transfer::RequestCopies;
                }
                return;
            }
            Image::Black => {
                self.scaled.clear();
                self.scaled.resize(width * height * 4, 0);
                &self.scaled[..]
            }
            Image::Pixels(pixels, row) => {
                let direct =
                    region.is_none() && target == (format.width, format.height) && row == target.0;
                if direct && !format.red_first {
                    pixels
                } else {
                    if direct {
                        self.scaled.clear();
                        self.scaled.extend_from_slice(pixels);
                    } else if !frames::scale(
                        pixels,
                        (row, format.height),
                        crop,
                        target,
                        &mut self.resizer,
                        &mut self.scaled,
                    ) {
                        return;
                    }
                    if format.red_first {
                        for pixel in self.scaled.as_chunks_mut::<4>().0 {
                            pixel.swap(0, 2);
                        }
                    }
                    &self.scaled[..]
                }
            }
        };
        self.frames.encode(
            Picture::Pixels {
                bgra,
                width,
                height,
            },
            region,
            changed,
        );
    }

    fn draw_imported(
        &mut self,
        held: NonNull<pw_sys::pw_buffer>,
        buffer: &Dmabuf<'_>,
        crop: Crop,
        region: Option<Region>,
        changed: f64,
    ) -> bool {
        let plane = Plane {
            fd: buffer.fd.as_raw_fd(),
            offset: buffer.offset,
            pitch: buffer.pitch,
        };
        let imported = match self.imported.entry(held) {
            Entry::Occupied(entry) if entry.get().0 == plane => entry.into_mut(),
            entry => {
                let Some(imported) = self.frames.import(buffer) else {
                    return false;
                };
                entry.insert_entry((plane, imported)).into_mut()
            }
        };
        let size = (
            usize::try_from(self.wanted.width).unwrap_or_default(),
            usize::try_from(self.wanted.height).unwrap_or_default(),
        );
        self.frames
            .encode_imported(&imported.1, crop, size, region, changed)
    }

    fn crop(&self, format: Format) -> (Crop, Option<Region>) {
        frames::crop(
            self.wanted.region,
            self.wanted.logical,
            (f64::from(format.width), f64::from(format.height)),
        )
    }
}

enum Image<'a> {
    Black,
    Dma(Dmabuf<'a>),
    NeedsCopy,
    Pixels(&'a [u8], u32),
}

struct Lent<'b> {
    buffer: &'b spa_sys::spa_buffer,
}

impl Lent<'_> {
    /// # Safety
    ///
    /// `buffer` is dequeued, and the result is dropped before `buffer` is queued back.
    unsafe fn of(buffer: NonNull<pw_sys::pw_buffer>) -> Self {
        // SAFETY: a dequeued `pw_buffer` points to its `spa_buffer` until it is queued back.
        let buffer = unsafe { &*buffer.as_ref().buffer };
        Self { buffer }
    }

    fn data(&self) -> Option<&spa_sys::spa_data> {
        if self.buffer.n_datas == 0 || self.buffer.datas.is_null() {
            return None;
        }
        // SAFETY: `datas` is non-null and points to at least one `spa_data`.
        Some(unsafe { &*self.buffer.datas })
    }

    fn meta(&self, kind: u32) -> Option<(NonNull<u8>, usize)> {
        let buffer = std::ptr::from_ref(self.buffer).cast_mut();
        // SAFETY: the buffer is valid, and the lookup only reads it.
        let meta = unsafe { spa_sys::spa_buffer_find_meta(buffer, kind).as_ref() }?;
        let data = NonNull::new(meta.data.cast::<u8>())?;
        Some((data, usize::try_from(meta.size).ok()?))
    }

    fn video(&self, format: Format) -> Option<Image<'_>> {
        let flags = self
            .meta(spa_sys::SPA_META_Header)
            .filter(|(_, size)| *size >= size_of::<spa_sys::spa_meta_header>())
            .map_or(0, |(header, _)| {
                // SAFETY: the metadata holds a header.
                unsafe { read::<spa_sys::spa_meta_header>(header, 0) }.flags
            });
        let data = self.data()?;
        // SAFETY: the descriptor lives for the duration of the dequeued buffer.
        let chunk = unsafe { data.chunk.as_ref() }?;
        if flags & spa_sys::SPA_META_HEADER_FLAG_CORRUPTED != 0
            || chunk.flags & spa_sys::SPA_CHUNK_FLAG_CORRUPTED.cast_signed() != 0
        {
            return None;
        }
        if flags & spa_sys::SPA_META_HEADER_FLAG_GAP != 0
            || chunk.flags & spa_sys::SPA_CHUNK_FLAG_EMPTY.cast_signed() != 0
        {
            return Some(Image::Black);
        }
        // PipeWire permits both byte counts to be zero for DMA-BUF. Only
        // import a known layout. Never interpret a tiled plane as mapped BGRA.
        if data.type_ == spa_sys::SPA_DATA_DmaBuf {
            let pitch = u32::try_from(chunk.stride).unwrap_or_default();
            let Ok(fd) = i32::try_from(data.fd) else {
                return Some(Image::NeedsCopy);
            };
            if !format.linear || fd < 0 || pitch < format.width.saturating_mul(4) {
                return Some(Image::NeedsCopy);
            }
            return Some(Image::Dma(Dmabuf {
                // SAFETY: the stream keeps this descriptor open until the buffer is returned.
                fd: unsafe { BorrowedFd::borrow_raw(fd) },
                width: format.width,
                height: format.height,
                offset: chunk.offset,
                pitch,
                modifier: LINEAR,
                red_first: format.red_first,
            }));
        }
        if !matches!(
            data.type_,
            spa_sys::SPA_DATA_MemFd | spa_sys::SPA_DATA_MemPtr
        ) || data.data.is_null()
        {
            return None;
        }
        let row = format.width.checked_mul(4)?;
        let stride = match chunk.stride {
            0 => row,
            stride => u32::try_from(stride).ok()?,
        };
        let length = stride.checked_mul(format.height)?;
        let offset = chunk.offset.checked_rem(data.maxsize)?;
        if stride < row
            || !stride.is_multiple_of(4)
            || length > chunk.size
            || length > data.maxsize - offset
        {
            return None;
        }
        // SAFETY: the full image is within both the valid chunk and the mapping.
        let pixels = unsafe {
            std::slice::from_raw_parts(data.data.cast::<u8>().add(offset as usize), length as usize)
        };
        Some(Image::Pixels(pixels, stride / 4))
    }

    fn changed(&self, format: Format, crop: Crop, target: (u32, u32)) -> Option<f64> {
        let Some((regions, size)) = self.meta(spa_sys::SPA_META_VideoDamage) else {
            return Some(1.0);
        };
        let bytes = size_of::<spa_sys::spa_meta_region>();
        if size == 0 || !size.is_multiple_of(bytes) {
            return Some(1.0);
        }
        let mut area = 0.0;
        let mut edge = false;
        for index in 0..size / bytes {
            // SAFETY: the metadata holds this complete rectangle.
            let region = unsafe { read::<spa_sys::spa_meta_region>(regions, index * bytes) }.region;
            if region.size.width == 0 || region.size.height == 0 {
                if index == 0 {
                    return Some(0.0);
                }
                break;
            }
            let x = f64::from(region.position.x);
            let y = f64::from(region.position.y);
            let right = x + f64::from(region.size.width);
            let bottom = y + f64::from(region.size.height);
            if x < 0.0
                || y < 0.0
                || right > f64::from(format.width)
                || bottom > f64::from(format.height)
            {
                return Some(1.0);
            }
            let width = right.min(crop.left + crop.width) - x.max(crop.left);
            let height = bottom.min(crop.top + crop.height) - y.max(crop.top);
            if width > 0.0 && height > 0.0 {
                area = width.mul_add(height, area);
            } else if width >= -(crop.width / f64::from(target.0)).max(1.0)
                && height >= -(crop.height / f64::from(target.1)).max(1.0)
            {
                edge = true;
            }
        }
        (edge || area > 0.0).then(|| (area / (crop.width * crop.height)).min(1.0))
    }

    fn cursor(&self) -> Option<Cursor<'_>> {
        let (meta, size) = self.meta(spa_sys::SPA_META_Cursor)?;
        if size < size_of::<spa_sys::spa_meta_cursor>() {
            return None;
        }
        // SAFETY: the metadata holds a cursor.
        let cursor = unsafe { read::<spa_sys::spa_meta_cursor>(meta, 0) };
        if cursor.id == 0 {
            return Some(Cursor {
                at: None,
                picture: None,
            });
        }
        let at = (f64::from(cursor.position.x), f64::from(cursor.position.y));
        let picture = bitmap(meta, size, &cursor).map(|(pixels, format, width, height)| Bitmap {
            pixels,
            format,
            width,
            height,
            hotspot: (f64::from(cursor.hotspot.x), f64::from(cursor.hotspot.y)),
        });
        Some(Cursor {
            at: Some(at),
            picture,
        })
    }
}

/// # Safety
///
/// The metadata holds a `T` at `offset`.
unsafe fn read<T>(meta: NonNull<u8>, offset: usize) -> T {
    // SAFETY: the caller guarantees that the metadata holds a `T` at `offset`.
    unsafe { meta.as_ptr().add(offset).cast::<T>().read_unaligned() }
}

fn bitmap<'m>(
    meta: NonNull<u8>,
    size: usize,
    cursor: &spa_sys::spa_meta_cursor,
) -> Option<(&'m [u8], u32, u32, u32)> {
    let offset = usize::try_from(cursor.bitmap_offset).ok()?;
    if offset < size_of::<spa_sys::spa_meta_cursor>()
        || offset.checked_add(size_of::<spa_sys::spa_meta_bitmap>())? > size
    {
        return None;
    }
    // SAFETY: the bitmap's header lies within the metadata.
    let bitmap = unsafe { read::<spa_sys::spa_meta_bitmap>(meta, offset) };
    let (width, height) = (bitmap.size.width, bitmap.size.height);
    let stride = usize::try_from(bitmap.stride).ok()?;
    let start = offset.checked_add(usize::try_from(bitmap.offset).ok()?)?;
    let row = usize::try_from(width).ok()?.checked_mul(4)?;
    let length = stride.checked_mul(usize::try_from(height).ok()?)?;
    if width == 0
        || height == 0
        || stride < row
        || start.checked_add(length)? > size
        || width > u32::from(LARGEST_POINTER)
        || height > u32::from(LARGEST_POINTER)
    {
        return None;
    }
    // SAFETY: the bitmap's pixels lie within the metadata.
    let pixels = unsafe { std::slice::from_raw_parts(meta.as_ptr().add(start), length) };
    Some((pixels, bitmap.format, width, height))
}

struct Cursor<'b> {
    at: Option<(f64, f64)>,
    picture: Option<Bitmap<'b>>,
}

struct Bitmap<'b> {
    pixels: &'b [u8],
    format: u32,
    width: u32,
    height: u32,
    hotspot: (f64, f64),
}

struct Position {
    generation: u64,
    visible: Option<(Pointer, Bytes)>,
}

impl Position {
    fn pointer(&self) -> Option<Pointer> {
        self.visible.as_ref().map(|(pointer, _)| *pointer)
    }
}

async fn send_pointer(mut changes: watch::Receiver<Option<Position>>, say: mpsc::Sender<Bytes>) {
    let mut known = CursorCache::default();
    while changes.changed().await.is_ok() {
        loop {
            let Ok(room) = say.reserve().await else {
                return;
            };
            let latest = changes.borrow_and_update();
            let Some(at) = latest.as_ref() else { break };
            if let Some((pointer, image)) = &at.visible
                && known.get(pointer.shape).is_none()
            {
                room.send(image.clone());
                known.remember(pointer.shape, ());
                continue;
            }
            room.send(link::json(&FromHelper::Pointer {
                generation: at.generation,
                pointer: at.pointer(),
            }));
            break;
        }
    }
}

struct Pointing {
    latest: watch::Sender<Option<Position>>,
    generation: u64,
    hand: Arc<Hand>,
    shape: Option<u64>,
    images: CursorCache<Bytes>,
}

impl Drop for Pointing {
    fn drop(&mut self) {
        self.latest.send_replace(None);
    }
}

impl Pointing {
    fn new(latest: watch::Sender<Option<Position>>, generation: u64, hand: Arc<Hand>) -> Self {
        Self {
            latest,
            generation,
            hand,
            shape: None,
            images: CursorCache::default(),
        }
    }

    fn look(&mut self, lent: &Lent<'_>, scale: f64, origin: (f64, f64)) {
        let Some(cursor) = lent.cursor() else {
            return;
        };
        if let Some((x, y)) = cursor.at {
            self.hand
                .shown((origin.0 + x / scale, origin.1 + y / scale));
        }
        if let Some(picture) = cursor.picture {
            self.learn(&picture, scale);
        }
        match cursor.at {
            Some((x, y)) => self.place((x / scale, y / scale)),
            None => self.show(None),
        }
    }

    fn place(&self, at: (f64, f64)) {
        let Some(shape) = self.shape else {
            return;
        };
        let pointer = Pointer {
            x: at.0,
            y: at.1,
            shape,
        };
        if let Some(image) = self.images.get(shape) {
            self.show(Some((pointer, image)));
        }
    }

    fn show(&self, visible: Option<(Pointer, &Bytes)>) {
        self.latest.send_if_modified(|latest| {
            if latest.as_ref().is_some_and(|at| {
                at.generation == self.generation && at.pointer() == visible.map(|(at, _)| at)
            }) {
                return false;
            }
            *latest = Some(Position {
                generation: self.generation,
                visible: visible.map(|(at, image)| (at, image.clone())),
            });
            true
        });
    }

    fn learn(&mut self, picture: &Bitmap<'_>, scale: f64) {
        let Some(rgba) = straight(picture) else {
            return;
        };
        let id = crate::common::shape_id((
            &rgba,
            picture.width,
            picture.height,
            picture.hotspot.0.to_bits(),
            picture.hotspot.1.to_bits(),
            scale.to_bits(),
        ));
        if self.images.get(id).is_none() {
            let Some(png) = png(&rgba, picture.width, picture.height) else {
                return;
            };
            let shape = Shape {
                id,
                png: STANDARD.encode(png),
                x: picture.hotspot.0 / scale,
                y: picture.hotspot.1 / scale,
                width: f64::from(picture.width) / scale,
                height: f64::from(picture.height) / scale,
            };
            self.images
                .remember(id, link::json(&FromHelper::Shape { shape }));
        }
        self.shape = Some(id);
    }
}

fn straight(picture: &Bitmap<'_>) -> Option<Vec<u8>> {
    let order: [usize; 4] = match picture.format {
        spa_sys::SPA_VIDEO_FORMAT_RGBA => [0, 1, 2, 3],
        spa_sys::SPA_VIDEO_FORMAT_BGRA => [2, 1, 0, 3],
        spa_sys::SPA_VIDEO_FORMAT_ARGB => [1, 2, 3, 0],
        spa_sys::SPA_VIDEO_FORMAT_ABGR => [3, 2, 1, 0],
        _ => return None,
    };
    let width = usize::try_from(picture.width).ok()?;
    let height = usize::try_from(picture.height).ok()?;
    let stride = picture.pixels.len() / height;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in picture.pixels.chunks_exact(stride).take(height) {
        for pixel in row[..width * 4].as_chunks::<4>().0 {
            let alpha = pixel[order[3]];
            for channel in &order[..3] {
                rgba.push(unpremultiplied(pixel[*channel], alpha));
            }
            rgba.push(alpha);
        }
    }
    Some(rgba)
}

pub(super) fn unpremultiplied(color: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let straight = u16::from(color) * 255 / u16::from(alpha);
    u8::try_from(straight).unwrap_or(u8::MAX)
}

fn format(modifier: Option<u64>) -> Option<Vec<u8>> {
    let mut object = spa::pod::object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        spa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        spa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        spa::pod::property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA,
        ),
        spa::pod::property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle {
                width: 1920,
                height: 1080
            },
            Rectangle {
                width: 1,
                height: 1
            },
            Rectangle {
                width: 16384,
                height: 16384
            }
        ),
        spa::pod::property!(
            FormatProperties::VideoFramerate,
            Fraction,
            Fraction { num: 0, denom: 1 }
        ),
        spa::pod::property!(
            FormatProperties::VideoMaxFramerate,
            Choice,
            Range,
            Fraction,
            Fraction {
                num: FRAME_RATE,
                denom: 1
            },
            Fraction { num: 1, denom: 1 },
            Fraction {
                num: FRAME_RATE,
                denom: 1
            }
        ),
    );
    if let Some(modifier) = modifier.and_then(|modifier| i64::try_from(modifier).ok()) {
        object.properties.push(Property {
            key: FormatProperties::VideoModifier.as_raw(),
            flags: PropertyFlags::MANDATORY | PropertyFlags::DONT_FIXATE,
            value: Value::Choice(ChoiceValue::Long(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Enum {
                    default: modifier,
                    alternatives: vec![modifier],
                },
            ))),
        });
    }
    serialize(object)
}

fn modifier(format: &Pod, info: &VideoInfoRaw) -> Option<u64> {
    format
        .as_object()
        .ok()?
        .find_prop(Id(spa_sys::SPA_FORMAT_VIDEO_modifier))?;
    Some(info.modifier())
}

fn metas() -> Vec<Vec<u8>> {
    let cursor = |side: i32| {
        i32::try_from(size_of::<spa_sys::spa_meta_cursor>() + size_of::<spa_sys::spa_meta_bitmap>())
            .unwrap_or_default()
            + side * side * 4
    };
    let region = i32::try_from(size_of::<spa_sys::spa_meta_region>()).unwrap_or_default();
    let header = i32::try_from(size_of::<spa_sys::spa_meta_header>()).unwrap_or_default();
    [
        (spa_sys::SPA_META_Header, Value::Int(header)),
        (
            spa_sys::SPA_META_VideoDamage,
            range(
                region * DAMAGE_RECTANGLES,
                region,
                region * DAMAGE_RECTANGLES,
            ),
        ),
        (
            spa_sys::SPA_META_Cursor,
            range(cursor(64), cursor(1), cursor(i32::from(LARGEST_POINTER))),
        ),
    ]
    .into_iter()
    .filter_map(|(kind, size)| {
        serialize(Object {
            type_: spa_sys::SPA_TYPE_OBJECT_ParamMeta,
            id: spa_sys::SPA_PARAM_Meta,
            properties: vec![
                Property {
                    key: spa_sys::SPA_PARAM_META_type,
                    flags: PropertyFlags::empty(),
                    value: Value::Id(Id(kind)),
                },
                Property {
                    key: spa_sys::SPA_PARAM_META_size,
                    flags: PropertyFlags::empty(),
                    value: size,
                },
            ],
        })
    })
    .collect()
}

const fn range(default: i32, min: i32, max: i32) -> Value {
    Value::Choice(ChoiceValue::Int(Choice(
        ChoiceFlags::empty(),
        ChoiceEnum::Range { default, min, max },
    )))
}

fn serialize(object: Object) -> Option<Vec<u8>> {
    PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(object))
        .ok()
        .map(|(bytes, _)| bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Format = Format {
        width: 2,
        height: 2,
        red_first: false,
        linear: true,
    };

    #[tokio::test]
    async fn a_stalled_link_delivers_the_last_cursor_even_without_another_frame() {
        let (say, mut output) = mpsc::channel(1);
        let (latest, changes) = watch::channel(None);
        let mut pointing = Pointing::new(latest, 7, Arc::default());
        let full = say.try_reserve().unwrap();
        let sender = tokio::spawn(send_pointer(changes, say.clone()));
        pointing.learn(
            &Bitmap {
                pixels: &[255; 4],
                format: spa_sys::SPA_VIDEO_FORMAT_RGBA,
                width: 1,
                height: 1,
                hotspot: (0., 0.),
            },
            1.,
        );
        pointing.place((2., 3.));
        drop(full);
        let image = output.recv().await.unwrap();
        let Some(link::Message::Said(FromHelper::Shape { shape })) =
            link::read(&mut image.as_ref()).await.unwrap()
        else {
            panic!("expected the cursor shape before its position")
        };
        pointing.place((5., 6.));
        assert_eq!(
            output.recv().await.unwrap(),
            link::json(&FromHelper::Pointer {
                generation: 7,
                pointer: Some(Pointer {
                    x: 5.,
                    y: 6.,
                    shape: shape.id
                }),
            })
        );
        let full = say.try_reserve().unwrap();
        pointing.place((9., 10.));
        pointing.show(None);
        drop(full);
        assert_eq!(
            output.recv().await.unwrap(),
            link::json(&FromHelper::Pointer {
                generation: 7,
                pointer: None,
            })
        );
        drop(pointing);
        sender.await.unwrap();
    }

    fn with_plane(kind: u32, mut chunk: spa_sys::spa_chunk, check: impl FnOnce(Lent<'_>)) {
        let file = std::fs::File::open("/dev/null").unwrap();
        let mut bytes = [0_u8; 32];
        let mut data = spa_sys::spa_data {
            type_: kind,
            flags: 0,
            fd: i64::from(file.as_raw_fd()),
            mapoffset: 0,
            maxsize: if kind == spa_sys::SPA_DATA_DmaBuf {
                0
            } else {
                32
            },
            data: bytes.as_mut_ptr().cast(),
            chunk: &raw mut chunk,
        };
        let buffer = spa_sys::spa_buffer {
            n_metas: 0,
            n_datas: 1,
            metas: std::ptr::null_mut(),
            datas: &raw mut data,
        };
        check(Lent { buffer: &buffer });
    }

    #[test]
    fn a_gpu_frame_does_not_have_to_advertise_a_byte_count() {
        let chunk = spa_sys::spa_chunk {
            offset: 0,
            size: 0,
            stride: 8,
            flags: 0,
        };
        with_plane(spa_sys::SPA_DATA_DmaBuf, chunk, |lent| {
            assert!(matches!(lent.video(FRAME), Some(Image::Dma(_))))
        });
        with_plane(spa_sys::SPA_DATA_MemFd, chunk, |lent| {
            assert!(lent.video(FRAME).is_none())
        });
    }

    #[test]
    fn a_short_plane_must_not_fill_the_picture_from_old_bytes() {
        let chunk = spa_sys::spa_chunk {
            offset: 0,
            size: 8,
            stride: 8,
            flags: 0,
        };
        with_plane(spa_sys::SPA_DATA_MemFd, chunk, |lent| {
            assert!(lent.video(FRAME).is_none())
        });
    }

    #[test]
    fn cursor_updates_and_neutral_frames_do_not_replay_old_pixels() {
        let chunk = spa_sys::spa_chunk {
            offset: 0,
            size: 16,
            stride: 8,
            flags: 0,
        };
        for kind in [spa_sys::SPA_DATA_MemFd, spa_sys::SPA_DATA_DmaBuf] {
            let flags = spa_sys::SPA_CHUNK_FLAG_CORRUPTED.cast_signed();
            with_plane(kind, spa_sys::spa_chunk { flags, ..chunk }, |lent| {
                assert!(lent.video(FRAME).is_none())
            });
            let flags = spa_sys::SPA_CHUNK_FLAG_EMPTY.cast_signed();
            with_plane(kind, spa_sys::spa_chunk { flags, ..chunk }, |lent| {
                assert!(matches!(lent.video(FRAME), Some(Image::Black)))
            });
        }
        with_plane(spa_sys::SPA_DATA_DmaBuf, chunk, |lent| {
            assert!(matches!(
                lent.video(Format {
                    linear: false,
                    ..FRAME
                }),
                Some(Image::NeedsCopy)
            ));
        });
    }

    #[test]
    fn a_mapped_picture_must_fit_at_its_offset_with_valid_rows() {
        for (offset, stride, size, valid) in [
            (0, 8, 16, true),
            (16, 8, 16, true),
            (17, 8, 16, false),
            (33, 0, 16, true),
            (0, -8, 16, false),
            (0, 4, 16, false),
            (0, 9, 18, false),
            (0, 12, 24, true),
            (0, 12, 16, false),
        ] {
            let chunk = spa_sys::spa_chunk {
                offset,
                size,
                stride,
                flags: 0,
            };
            with_plane(spa_sys::SPA_DATA_MemPtr, chunk, |lent| {
                assert_eq!(
                    matches!(lent.video(FRAME), Some(Image::Pixels(_, _))),
                    valid,
                    "{chunk:?}"
                );
            });
        }
    }

    fn damage(rects: &[(i32, i32, u32, u32)]) -> Option<f64> {
        let mut regions: Vec<_> = rects
            .iter()
            .map(|&(x, y, width, height)| spa_sys::spa_meta_region {
                region: spa_sys::spa_region {
                    position: spa_sys::spa_point { x, y },
                    size: spa_sys::spa_rectangle { width, height },
                },
            })
            .collect();
        let mut meta = spa_sys::spa_meta {
            type_: spa_sys::SPA_META_VideoDamage,
            size: u32::try_from(size_of_val(regions.as_slice())).unwrap(),
            data: regions.as_mut_ptr().cast(),
        };
        let buffer = spa_sys::spa_buffer {
            n_metas: 1,
            n_datas: 0,
            metas: &raw mut meta,
            datas: std::ptr::null_mut(),
        };
        let crop = Crop {
            left: 160.0,
            top: 120.0,
            width: 160.0,
            height: 120.0,
        };
        let format = Format {
            width: 320,
            height: 240,
            ..FRAME
        };
        Lent { buffer: &buffer }.changed(format, crop, (80, 60))
    }

    #[test]
    fn motion_is_relative_to_the_shared_area() {
        assert_eq!(damage(&[(0, 0, 64, 32)]), None);
        assert_eq!(damage(&[(156, 120, 3, 8)]), Some(0.0));
        assert_eq!(damage(&[(160, 120, 160, 120)]), Some(1.0));
        assert_eq!(damage(&[(80, 60, 160, 120)]), Some(0.25));
        assert_eq!(damage(&[(0, 0, 8, 8), (160, 120, 80, 60)]), Some(0.25));
        assert_eq!(damage(&[(0, 0, 0, 0)]), Some(0.0));
        assert_eq!(damage(&[(-20, 0, 8, 8)]), Some(1.0));
        assert_eq!(damage(&[(0, 0, 8, u32::MAX)]), Some(1.0));
    }

    fn negotiated(modifier: Option<Value>) -> Vec<u8> {
        let mut object = spa::pod::object!(
            SpaTypes::ObjectParamFormat,
            ParamType::Format,
            spa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
            spa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
            spa::pod::property!(FormatProperties::VideoFormat, Id, VideoFormat::BGRx),
        );
        if let Some(value) = modifier {
            object.properties.push(Property {
                key: FormatProperties::VideoModifier.as_raw(),
                flags: PropertyFlags::empty(),
                value,
            });
        }
        serialize(object).unwrap()
    }

    fn stated(modifier: Option<Value>) -> Option<u64> {
        let format = negotiated(modifier);
        let format = Pod::from_bytes(&format).unwrap();
        let mut info = VideoInfoRaw::new();
        info.parse(format).unwrap();
        super::modifier(format, &info)
    }

    #[test]
    fn only_a_layout_that_the_stream_states_reaches_the_gpu() {
        let fixed = |modifier| {
            Value::Choice(ChoiceValue::Long(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::None(modifier),
            )))
        };
        assert_eq!(stated(Some(fixed(0))), Some(LINEAR));
        assert_eq!(stated(Some(Value::Long(0))), Some(LINEAR));
        assert_eq!(stated(None), None);
        let x_tiled = 0x0100_0000_0000_0001;
        assert_eq!(stated(Some(fixed(x_tiled))), Some(x_tiled.cast_unsigned()));
    }
}
