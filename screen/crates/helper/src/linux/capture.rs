//! The shown display's frames: a `PipeWire` stream from the desktop's portal on a thread of its
//! own, cropped and scaled to the size that the host asks for, then encoded. Frames stay in the
//! GPU's memory when the encoder can read them there, and come in shared memory otherwise. The
//! pointer comes with the frames but apart from them, so that viewers draw it themselves.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash as _, Hasher as _},
    os::fd::{BorrowedFd, OwnedFd},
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
use screen::link::{self, FromHelper, Pointer, Shape};
use stream::Region;
use stream_encode::{Crop, Dmabuf, Imported, Picture};
use tokio::sync::mpsc;

use super::{
    frames::{self, Frames, LARGEST_POINTER},
    hand::Hand,
    session::Event,
};
use crate::common::png;

/// Frames a second at most, as viewers show them.
const FRAME_RATE: u32 = 60;
/// The changed rectangles that a frame lists at most.
const DAMAGE_RECTANGLES: i32 = 16;
/// `DRM_FORMAT_MOD_LINEAR`: rows one after the other, which a GPU reads whichever GPU drew them.
const LINEAR: u64 = 0;

/// What the host asks the capture to show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Wanted {
    /// The `PipeWire` node of the display's stream.
    pub(super) node: u32,
    /// Where the display's top left is on the desktop, in points.
    pub(super) origin: (f64, f64),
    /// The display's size in points.
    pub(super) logical: (f64, f64),
    /// The stream's size in pixels that `logical` and the host's order follow, or `None` before
    /// the stream told it, when they follow its first size.
    pub(super) stream: Option<(u32, u32)>,
    /// The part of the display to capture, in its points, or `None` for all of it.
    pub(super) region: Option<Region>,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// The `PipeWire` thread of one portal session, which shows one display at a time.
pub(super) struct Video {
    orders: pw::channel::Sender<Order>,
    thread: Option<JoinHandle<()>>,
}

enum Order {
    Show(Wanted, Arc<Frames>),
    /// The helper put the pointer here, in the shown display's points, and the desktop did not
    /// show it there: `KWin` at times sends no picture for a move of the pointer alone.
    Point((f64, f64)),
    /// The encoder needs the newest picture again.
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
        let thread = std::thread::Builder::new()
            .name("kodosi-screen-video".to_owned())
            .spawn(move || work(remote, taken, &say, &events, &hand))
            .ok()?;
        Some(Self {
            orders,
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
        drop(self.orders.send(Order::Quit));
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

fn work(
    remote: OwnedFd,
    taken: pw::channel::Receiver<Order>,
    say: &mpsc::Sender<Bytes>,
    events: &mpsc::UnboundedSender<Event>,
    hand: &Arc<Hand>,
) {
    let failed = |problem: &str| drop(events.send(Event::Failed(problem.to_owned())));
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
                    drop(events.send(Event::Failed(problem.to_owned())));
                    main.quit();
                }
            }
        })
        .register();
    let shown: Rc<RefCell<Option<Shown>>> = Rc::default();
    let orders = taken.attach(main.loop_(), {
        let (main, core, shown, say, events, hand) = (
            main.clone(),
            core.clone(),
            Rc::clone(&shown),
            say.clone(),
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
                let pointing = Pointing::new(say.clone(), Arc::clone(&hand));
                match Shown::start(&core, wanted, frames, pointing, events.clone()) {
                    Ok(started) => *current = Some(started),
                    Err(problem) => drop(events.send(Event::Failed(problem))),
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
    // Each stream goes before its connection, and each listener before what it listens to.
    shown.borrow_mut().take();
    drop(orders);
    drop(ended);
    drop(core);
}

/// The stream of the shown display.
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
            .param_changed(|_, drawing, id, param| {
                if id == ParamType::Format.as_raw()
                    && let Some(param) = param
                {
                    drawing.borrow_mut().negotiated(param);
                }
            })
            .remove_buffer(|_, drawing, buffer| drawing.borrow_mut().removed(buffer))
            .process(|stream, drawing| {
                let copies = drawing.try_borrow_mut().is_ok_and(|mut drawing| {
                    drawing.take(stream);
                    drawing.wants_copies()
                });
                if copies {
                    copy(stream);
                }
            })
            .register()
            .map_err(|error| error.to_string())?;
        // The metadata comes with the format, so that the buffers are not made again later and the
        // first frame, which carries the only picture of the pointer until it changes, stays.
        let params: Vec<Vec<u8>> = imports
            .then(|| format(Some(LINEAR)))
            .into_iter()
            .chain([format(None)])
            .flatten()
            .chain(metas())
            .collect();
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
        self.change(|drawing| drawing.want(wanted, frames));
    }

    /// Changes what the drawing shows, and asks the stream for frames in shared memory when the
    /// encoder could not read the frame in the GPU's memory.
    fn change(&self, change: impl FnOnce(&mut Drawing)) {
        let copies = {
            let mut drawing = self.drawing.borrow_mut();
            change(&mut drawing);
            drawing.wants_copies()
        };
        if copies {
            copy(&self.stream);
        }
    }
}

/// Asks the stream for frames in shared memory, which the processor reads.
fn copy(stream: &pw::stream::Stream) {
    let Some(format) = format(None) else {
        return;
    };
    if let Some(format) = Pod::from_bytes(&format) {
        drop(stream.update_params(&mut [format]));
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        if let Some(held) = self.drawing.borrow_mut().held.take() {
            // SAFETY: the stream lent the buffer and has it back once.
            unsafe { self.stream.queue_raw_buffer(held.as_ptr()) };
        }
        drop(self.stream.disconnect());
    }
}

/// What the stream negotiated.
#[derive(Debug, Clone, Copy)]
struct Format {
    width: u32,
    height: u32,
    /// Red comes before blue, which the encoder takes the other way round.
    red_first: bool,
    /// The stream states that frames in the GPU's memory lie there in rows one after the other,
    /// the only layout that the encoder reads there.
    linear: bool,
}

/// The frames of one stream, and what the helper draws of them for the encoder.
struct Drawing {
    wanted: Wanted,
    frames: Arc<Frames>,
    events: mpsc::UnboundedSender<Event>,
    format: Option<Format>,
    /// The stream's first size in pixels.
    first: Option<(u32, u32)>,
    /// Pixels per point of the display, from the last format that the host's order follows.
    scale: f64,
    /// The newest frame, which the stream lends until a newer one comes, so that a new size or
    /// region shows at once, even when the screen does not change.
    held: Option<NonNull<pw_sys::pw_buffer>>,
    /// The encoder's GPU's surfaces of the stream's buffers in the GPU's memory.
    imported: HashMap<NonNull<pw_sys::pw_buffer>, Imported>,
    /// The encoder could not read a frame in the GPU's memory, so the rest come in shared
    /// memory; `wants_copies` until the stream was asked for that.
    unimportable: bool,
    wants_copies: bool,
    resizer: Resizer,
    scaled: Vec<u8>,
    /// The next picture changes all of what viewers see.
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
            unimportable: false,
            wants_copies: false,
            resizer: Resizer::new(),
            scaled: Vec::new(),
            fresh: true,
            pointer,
        }
    }

    fn failed(&self, problem: &str) {
        drop(self.events.send(Event::Failed(problem.to_owned())));
    }

    /// Shows the frame in another size or region.
    fn want(&mut self, wanted: Wanted, frames: Arc<Frames>) {
        if !Arc::ptr_eq(&self.frames, &frames) {
            self.imported.clear();
        }
        self.wanted = wanted;
        self.frames = frames;
        self.redraw();
    }

    /// Encodes the held frame again, as all new.
    fn redraw(&mut self) {
        self.fresh = true;
        self.draw(1.0);
    }

    /// Once, after the encoder could not read a frame in the GPU's memory.
    fn wants_copies(&mut self) -> bool {
        std::mem::take(&mut self.wants_copies)
    }

    fn negotiated(&mut self, param: &Pod) {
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

    /// Whether the host's order follows the stream's size. A display that turns or takes
    /// another resolution changes the size first, and its frames wait for the order that
    /// follows: they would show in the old shape.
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

    /// Takes the frames that came, and draws the newest.
    fn take(&mut self, stream: &pw::stream::Stream) {
        let mut newest = None;
        let mut changed: f64 = 0.0;
        loop {
            // SAFETY: the stream is valid during its callback.
            let buffer = unsafe { pw_sys::pw_stream_dequeue_buffer(stream.as_raw_ptr()) };
            let Some(buffer) = NonNull::new(buffer) else {
                break;
            };
            let scale = self.pixels_per_point();
            // SAFETY: the stream lent the buffer, which stays valid until it goes back.
            let lent = unsafe { Lent::of(buffer) };
            self.pointer.look(&lent, scale, self.wanted.origin);
            if lent.shows_video() {
                changed = (changed + lent.changed(self.format)).min(1.0);
                if let Some(older) = newest.replace(buffer) {
                    // SAFETY: the stream lent the buffer and has it back once.
                    unsafe { stream.queue_raw_buffer(older.as_ptr()) };
                }
            } else {
                // SAFETY: as above.
                unsafe { stream.queue_raw_buffer(buffer.as_ptr()) };
            }
        }
        let Some(newest) = newest else {
            return;
        };
        if let Some(earlier) = self.held.replace(newest) {
            // SAFETY: as above.
            unsafe { stream.queue_raw_buffer(earlier.as_ptr()) };
        }
        self.draw(changed);
    }

    fn pixels_per_point(&mut self) -> f64 {
        if let Some(format) = self.format.filter(|format| self.fits(*format)) {
            self.scale = f64::from(format.width) / self.wanted.logical.0.max(1.0);
        }
        self.scale
    }

    /// Encodes the held frame as the host wants it.
    fn draw(&mut self, changed: f64) {
        let (Some(held), Some(format)) = (self.held, self.format) else {
            return;
        };
        if !self.fits(format) {
            return;
        }
        // SAFETY: the stream lent the held buffer until the helper gives it back.
        let lent = unsafe { Lent::of(held) };
        if let Some(buffer) = lent.dmabuf(format) {
            if !self.unimportable {
                let changed = if std::mem::take(&mut self.fresh) {
                    1.0
                } else {
                    changed
                };
                self.unimportable = !self.draw_imported(held, &buffer, changed);
                if self.unimportable {
                    self.imported.clear();
                    self.wants_copies = true;
                }
            }
            return;
        }
        let Some((pixels, stride)) = lent.pixels(format) else {
            return;
        };
        let changed = if std::mem::take(&mut self.fresh) {
            1.0
        } else {
            changed
        };
        let (width, height) = (
            usize::try_from(format.width).unwrap_or_default(),
            usize::try_from(format.height).unwrap_or_default(),
        );
        let (crop, region) = self.crop(format);
        let target = (self.wanted.width, self.wanted.height);
        if region.is_none() && target == (format.width, format.height) && stride == width * 4 {
            if !format.red_first {
                self.frames.encode(
                    Picture::Pixels {
                        bgra: pixels,
                        width,
                        height,
                    },
                    None,
                    changed,
                );
                return;
            }
            self.scaled.clear();
            self.scaled.extend_from_slice(&pixels[..width * height * 4]);
        } else {
            let Ok(row) = u32::try_from(stride / 4) else {
                return;
            };
            if !frames::scale(
                pixels,
                (row, format.height),
                crop,
                target,
                &mut self.resizer,
                &mut self.scaled,
            ) {
                return;
            }
        }
        if format.red_first {
            for pixel in self.scaled.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        self.frames.encode(
            Picture::Pixels {
                bgra: &self.scaled,
                width: usize::try_from(target.0).unwrap_or_default(),
                height: usize::try_from(target.1).unwrap_or_default(),
            },
            region,
            changed,
        );
    }

    /// Encodes the held frame in the GPU's memory as the host wants it; false when the encoder
    /// cannot read it there.
    fn draw_imported(
        &mut self,
        held: NonNull<pw_sys::pw_buffer>,
        buffer: &Dmabuf<'_>,
        changed: f64,
    ) -> bool {
        let Some(format) = self.format else {
            return false;
        };
        if !self.imported.contains_key(&held) {
            let Some(imported) = self.frames.import(buffer) else {
                return false;
            };
            self.imported.insert(held, imported);
        }
        let Some(imported) = self.imported.get(&held) else {
            return false;
        };
        let (crop, region) = self.crop(format);
        let size = (
            usize::try_from(self.wanted.width).unwrap_or_default(),
            usize::try_from(self.wanted.height).unwrap_or_default(),
        );
        self.frames
            .encode_imported(imported, crop, size, region, changed)
    }

    /// The pixels of the frame that the host wants, and the region of the display in its points,
    /// or `None` for all of it.
    fn crop(&self, format: Format) -> (Crop, Option<Region>) {
        frames::crop(
            self.wanted.region,
            self.wanted.logical,
            (f64::from(format.width), f64::from(format.height)),
        )
    }
}

/// A buffer that the stream lent the helper.
struct Lent<'b> {
    buffer: &'b spa_sys::spa_buffer,
}

impl Lent<'_> {
    /// # Safety
    ///
    /// The stream lent `buffer`, and the result goes before the buffer goes back.
    unsafe fn of(buffer: NonNull<pw_sys::pw_buffer>) -> Self {
        // SAFETY: a lent buffer has its SPA buffer, which lives as long as the lending.
        let buffer = unsafe { &*buffer.as_ref().buffer };
        Self { buffer }
    }

    fn data(&self) -> Option<&spa_sys::spa_data> {
        if self.buffer.n_datas == 0 || self.buffer.datas.is_null() {
            return None;
        }
        // SAFETY: the buffer has at least one data.
        Some(unsafe { &*self.buffer.datas })
    }

    fn chunk(&self) -> Option<&spa_sys::spa_chunk> {
        let data = self.data()?;
        // SAFETY: a data's chunk is null or valid.
        unsafe { data.chunk.as_ref() }
    }

    /// A metadata of the buffer and its size in bytes.
    fn meta(&self, kind: u32) -> Option<(NonNull<u8>, usize)> {
        let buffer = std::ptr::from_ref(self.buffer).cast_mut();
        // SAFETY: the buffer is valid, and the lookup only reads it.
        let meta = unsafe { spa_sys::spa_buffer_find_meta(buffer, kind).as_ref() }?;
        let data = NonNull::new(meta.data.cast::<u8>())?;
        Some((data, usize::try_from(meta.size).ok()?))
    }

    /// False for a frame that only moves the pointer, whose picture did not change.
    fn shows_video(&self) -> bool {
        let corrupted = self
            .meta(spa_sys::SPA_META_Header)
            .filter(|(_, size)| *size >= size_of::<spa_sys::spa_meta_header>())
            .is_some_and(|(header, _)| {
                // SAFETY: the metadata holds a header.
                let header = unsafe { read::<spa_sys::spa_meta_header>(header, 0) };
                header.flags & spa_sys::SPA_META_HEADER_FLAG_CORRUPTED != 0
            });
        !corrupted
            && self.chunk().is_some_and(|chunk| {
                chunk.size > 0 && chunk.flags & spa_sys::SPA_CHUNK_FLAG_CORRUPTED.cast_signed() == 0
            })
    }

    /// The frame in the GPU's memory, when it is there in the layout that the stream states.
    fn dmabuf(&self, format: Format) -> Option<Dmabuf<'_>> {
        let data = self.data()?;
        if data.type_ != spa_sys::SPA_DATA_DmaBuf || !format.linear {
            return None;
        }
        let chunk = self.chunk()?;
        let fd = i32::try_from(data.fd).ok().filter(|fd| *fd >= 0)?;
        Some(Dmabuf {
            // SAFETY: the stream keeps the buffer's descriptor open while it lends the buffer.
            fd: unsafe { BorrowedFd::borrow_raw(fd) },
            width: format.width,
            height: format.height,
            offset: chunk.offset,
            pitch: u32::try_from(chunk.stride).ok()?,
            modifier: LINEAR,
            red_first: format.red_first,
        })
    }

    /// The bytes of the frame and the length of its rows.
    fn pixels(&self, format: Format) -> Option<(&[u8], usize)> {
        let data = self.data()?;
        let chunk = self.chunk()?;
        let width = usize::try_from(format.width).ok()?;
        let height = usize::try_from(format.height).ok()?;
        let stride = match usize::try_from(chunk.stride) {
            Ok(stride) if stride >= width * 4 => stride,
            _ => width * 4,
        };
        let offset = usize::try_from(chunk.offset).ok()?;
        let length = stride.checked_mul(height)?;
        if data.data.is_null()
            || offset.checked_add(length)? > usize::try_from(data.maxsize).ok()?
        {
            return None;
        }
        // SAFETY: the stream mapped `maxsize` bytes at `data`, which hold the frame.
        let pixels =
            unsafe { std::slice::from_raw_parts(data.data.cast::<u8>().add(offset), length) };
        Some((pixels, stride))
    }

    /// The share of the picture that changed, as far as the stream says.
    fn changed(&self, format: Option<Format>) -> f64 {
        let (Some(format), Some((regions, size))) =
            (format, self.meta(spa_sys::SPA_META_VideoDamage))
        else {
            return 1.0;
        };
        let count = size / size_of::<spa_sys::spa_meta_region>();
        let all = f64::from(format.width) * f64::from(format.height);
        let mut area = 0.0;
        for index in 0..count {
            // SAFETY: the metadata holds `count` regions.
            let region = unsafe {
                read::<spa_sys::spa_meta_region>(
                    regions,
                    index * size_of::<spa_sys::spa_meta_region>(),
                )
            };
            let size = region.region.size;
            if size.width == 0 || size.height == 0 {
                break;
            }
            area = f64::from(size.width).mul_add(f64::from(size.height), area);
        }
        if all > 0.0 {
            (area / all).min(1.0)
        } else {
            1.0
        }
    }

    /// Where the pointer is and its picture when it changed, in the stream's pixels.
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

/// Copies a structure out of a metadata, whose bytes need not be aligned for it.
///
/// # Safety
///
/// The metadata holds a `T` at `offset`.
unsafe fn read<T>(meta: NonNull<u8>, offset: usize) -> T {
    // SAFETY: as the caller promises.
    unsafe { meta.as_ptr().add(offset).cast::<T>().read_unaligned() }
}

/// A cursor's bitmap, when the metadata holds a whole one.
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

/// What the host knows of the pointer.
#[derive(Clone, Copy, PartialEq)]
enum Known {
    Nothing,
    Where(Option<Pointer>),
}

/// Where the pointer is over the shown display and what it looks like, as the host knows it.
struct Pointing {
    say: mpsc::Sender<Bytes>,
    hand: Arc<Hand>,
    told: Known,
    /// The shapes that the host has.
    shapes: HashSet<u64>,
    shape: Option<u64>,
    /// A shape that the host does not have yet. The desktop sends each picture of the pointer
    /// once, so it waits for room on the link rather than going.
    unsent: Option<Shape>,
}

impl Pointing {
    fn new(say: mpsc::Sender<Bytes>, hand: Arc<Hand>) -> Self {
        Self {
            say,
            hand,
            told: Known::Nothing,
            shapes: HashSet::new(),
            shape: None,
            unsent: None,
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
        if let Some(shape) = &self.unsent {
            let id = shape.id;
            let message = link::json(&FromHelper::Shape {
                shape: shape.clone(),
            });
            if self.say.try_send(message).is_err() {
                return;
            }
            self.shapes.insert(id);
            self.unsent = None;
        }
        let pointer = match (cursor.at, self.shape) {
            (Some((x, y)), Some(shape)) => Some(Pointer {
                x: x / scale,
                y: y / scale,
                shape,
            }),
            (Some(_), None) => return,
            (None, _) => None,
        };
        if self.told != Known::Where(pointer)
            && self
                .say
                .try_send(link::json(&FromHelper::Pointer { pointer }))
                .is_ok()
        {
            self.told = Known::Where(pointer);
        }
    }

    /// Tells the host where the pointer is, in the display's points, in its last shape.
    fn place(&mut self, at: (f64, f64)) {
        let Some(shape) = self.shape else {
            return;
        };
        let pointer = Some(Pointer {
            x: at.0,
            y: at.1,
            shape,
        });
        if self.told != Known::Where(pointer)
            && self
                .say
                .try_send(link::json(&FromHelper::Pointer { pointer }))
                .is_ok()
        {
            self.told = Known::Where(pointer);
        }
    }

    /// Names a pointer picture by its pixels and hotspot, for the host to have it once.
    fn learn(&mut self, picture: &Bitmap<'_>, scale: f64) {
        let Some(rgba) = straight(picture) else {
            return;
        };
        let mut hasher = DefaultHasher::new();
        rgba.hash(&mut hasher);
        picture.width.hash(&mut hasher);
        picture.hotspot.0.to_bits().hash(&mut hasher);
        picture.hotspot.1.to_bits().hash(&mut hasher);
        let id = hasher.finish();
        if !self.shapes.contains(&id) {
            let Some(png) = png(&rgba, picture.width, picture.height) else {
                return;
            };
            self.unsent = Some(Shape {
                id,
                png: STANDARD.encode(png),
                x: picture.hotspot.0 / scale,
                y: picture.hotspot.1 / scale,
                width: f64::from(picture.width) / scale,
                height: f64::from(picture.height) / scale,
            });
        }
        self.shape = Some(id);
    }
}

/// The pointer's pixels as rows of straight red, green, blue and alpha.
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

/// Desktops hand pointer pictures over with their colors multiplied by their alpha.
pub(super) fn unpremultiplied(color: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let straight = u16::from(color) * 255 / u16::from(alpha);
    u8::try_from(straight).unwrap_or(u8::MAX)
}

/// A format that the helper takes: four bytes a pixel, at most as many frames as viewers show; in
/// the GPU's memory with `modifier`, else in shared memory.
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
        // A compositor without one of these modifiers takes the next format, in shared memory;
        // one with them chooses among them.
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

/// The modifier that a negotiated format states for frames in the GPU's memory, as `info` read
/// it from the format. A format without one leaves their layout to the compositor and the
/// driver, which the encoder cannot know. Compositors state it as a choice of one value, which
/// `info` reads as well as a plain value.
fn modifier(format: &Pod, info: &VideoInfoRaw) -> Option<u64> {
    format
        .as_object()
        .ok()?
        .find_prop(Id(spa_sys::SPA_FORMAT_VIDEO_modifier))?;
    Some(info.modifier())
}

/// The metadata that the helper reads: the header, the changed rectangles and the pointer.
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

    /// A negotiated format, with the modifier property when one is given.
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
