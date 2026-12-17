use crate::common::Frames;
use std::{
    ffi::c_void,
    os::fd::OwnedFd,
    ptr::NonNull,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use fast_image_resize::Resizer;
use rustix::{
    event::{PollFd, PollFlags, Timespec},
    fs::MemfdFlags,
    mm::{MapFlags, ProtFlags},
};
use screen::link::{Pointer, Shape, Source, WindowId};
use stream::Region;
use stream_encode::{Crop, Picture};
use tokio::sync::{mpsc, oneshot};
use x11rb::{
    NONE,
    connection::Connection as _,
    protocol::{
        Event as Happened,
        damage::{self, ConnectionExt as _},
        screensaver::ConnectionExt as _,
        shm::{self, ConnectionExt as _},
        xfixes::{self, ConnectionExt as _},
        xproto::{
            self, ConnectionExt as _, CreateGCAux, ImageFormat, ImageOrder, Rectangle, ScreenSaver,
            SubwindowMode, Window,
        },
    },
    rust_connection::RustConnection,
};

use super::{Monitor, Server, problem, session::Event, window};
use crate::{
    common::png,
    linux::{
        capture::unpremultiplied,
        frames::{self, LARGEST_POINTER},
        hand::Hand,
    },
};

const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 60);
const POINTER_EVERY: Duration = Duration::from_millis(16);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Wanted {
    pub(super) monitor: Monitor,
    pub(super) window: Option<WindowId>,
    pub(super) region: Option<Region>,
    pub(super) width: u32,
    pub(super) height: u32,
}

struct Shared {
    wanted: Mutex<Wanted>,
    fresh: AtomicBool,
    stopping: AtomicBool,
}

impl Shared {
    fn wanted(&self) -> Wanted {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }
}

pub(super) struct Capture {
    pub(super) source: Source,
    pub(super) window: Option<WindowId>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub(super) async fn start(
        server: Server,
        source: Source,
        wanted: Wanted,
        frames: Arc<Frames>,
        say: mpsc::Sender<Bytes>,
        events: mpsc::UnboundedSender<Event>,
        hand: Arc<Hand>,
    ) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            wanted: Mutex::new(wanted),
            fresh: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
        });
        let (ready, started) = oneshot::channel();
        let taking = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("kodosi-screen-capture".to_owned())
            .spawn(move || {
                match Screen::open(server, &events, wanted)
                    .and_then(|screen| Taking::new(screen, wanted, taking))
                {
                    Ok(taking) => {
                        drop(ready.send(Ok(())));
                        taking.run(
                            &frames,
                            &events,
                            Pointing::new(say, frames.generation, hand),
                        );
                    }
                    Err(problem) => drop(ready.send(Err(problem))),
                }
            })
            .map_err(|error| error.to_string())?;
        started
            .await
            .unwrap_or_else(|_| Err("the capture did not start".to_owned()))?;
        Ok(Self {
            source,
            window: wanted.window,
            shared,
            thread: Some(thread),
        })
    }

    pub(super) fn update(&self, wanted: Wanted) {
        *self
            .shared
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = wanted;
        self.redraw();
    }

    pub(super) fn accepts(&self, wanted: Wanted) -> bool {
        let current = self.shared.wanted();
        current.window == wanted.window
            && (wanted.window.is_none() || current.monitor == wanted.monitor)
    }

    pub(super) fn redraw(&self) {
        self.shared.fresh.store(true, Ordering::Relaxed);
    }

    pub(super) async fn stop(mut self) {
        self.shared.stopping.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            drop(tokio::task::spawn_blocking(move || thread.join()).await);
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::Relaxed);
    }
}

pub(super) fn check(server: Server) -> Result<(), String> {
    let (x, screen) = server
        .connect()
        .map_err(|unreached| unreached.to_string())?;
    Capturable::of(&x, screen).map(drop)
}

struct Capturable {
    root: Window,
    depth: u8,
    shared_pixmaps: bool,
}

impl Capturable {
    fn of(x: &RustConnection, screen: usize) -> Result<Self, String> {
        let setup = x.setup();
        let shown = setup
            .roots
            .get(screen)
            .ok_or("the X server has no such screen")?;
        let (root, depth) = (shown.root, shown.root_depth);
        let bits = setup
            .pixmap_formats
            .iter()
            .find(|format| format.depth == depth)
            .map(|format| format.bits_per_pixel);
        let visual = shown
            .allowed_depths
            .iter()
            .flat_map(|allowed| &allowed.visuals)
            .find(|visual| visual.visual_id == shown.root_visual);
        let blue_last = visual.is_some_and(|visual| {
            (visual.red_mask, visual.green_mask, visual.blue_mask) == (0xff_0000, 0xff00, 0xff)
        });
        if bits != Some(32) || setup.image_byte_order != ImageOrder::LSB_FIRST || !blue_last {
            return Err(
                "the X server keeps its pixels in a way that Kodosi Screen does not take"
                    .to_owned(),
            );
        }
        let memory = x
            .shm_query_version()
            .map_err(problem)?
            .reply()
            .map_err(problem)?;
        if (memory.major_version, memory.minor_version) < (1, 2) {
            return Err("the X server's MIT-SHM is older than 1.2".to_owned());
        }
        x.damage_query_version(1, 1)
            .map_err(problem)?
            .reply()
            .map_err(problem)?;
        x.xfixes_query_version(5, 0)
            .map_err(problem)?
            .reply()
            .map_err(problem)?;
        Ok(Self {
            root,
            depth,
            shared_pixmaps: memory.shared_pixmaps
                && memory.pixmap_format == u8::from(ImageFormat::Z_PIXMAP),
        })
    }
}

struct Screen {
    x: RustConnection,
    drawable: xproto::Drawable,
    depth: u8,
    damage: damage::Damage,
    region: xfixes::Region,
    shared_pixmaps: bool,
}

impl Screen {
    fn open(
        server: Server,
        events: &mpsc::UnboundedSender<Event>,
        wanted: Wanted,
    ) -> Result<Self, String> {
        let (x, screen) = server
            .connect()
            .map_err(|unreached| unreached.report(events))?;
        let Capturable {
            root,
            depth,
            shared_pixmaps,
        } = Capturable::of(&x, screen)?;
        let (drawable, depth, watched) = if let Some(target) = wanted.window {
            let (pixmap, depth) = window::pixmap(&x, target, wanted.monitor)
                .ok_or("the X server cannot isolate that window")?;
            (
                pixmap,
                depth,
                Window::try_from(target.native).map_err(problem)?,
            )
        } else {
            x.xfixes_select_cursor_input(root, xfixes::CursorNotifyMask::DISPLAY_CURSOR)
                .map_err(problem)?;
            (root, depth, root)
        };
        let damage = x.generate_id().map_err(problem)?;
        x.damage_create(damage, watched, damage::ReportLevel::NON_EMPTY)
            .map_err(problem)?
            .check()
            .map_err(problem)?;
        let region = x.generate_id().map_err(problem)?;
        x.xfixes_create_region(region, &[]).map_err(problem)?;
        drop(x.force_screen_saver(ScreenSaver::RESET));
        if x.screensaver_query_version(1, 1)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some()
        {
            drop(x.screensaver_suspend(1));
        }
        x.flush().map_err(problem)?;
        Ok(Self {
            x,
            drawable,
            depth,
            damage,
            region,
            shared_pixmaps,
        })
    }

    fn damaged(&self) -> Result<Vec<Rectangle>, String> {
        self.x
            .damage_subtract(self.damage, NONE, self.region)
            .map_err(problem)?;
        Ok(self
            .x
            .xfixes_fetch_region(self.region)
            .map_err(problem)?
            .reply()
            .map_err(problem)?
            .rectangles)
    }
}

struct Mapping {
    map: NonNull<c_void>,
    length: usize,
}

impl Mapping {
    fn new(memory: &OwnedFd, length: usize) -> Result<Self, String> {
        // SAFETY: the kernel picks a fresh address range, and `memory` holds `length` bytes.
        let map = unsafe {
            rustix::mm::mmap(
                std::ptr::null_mut(),
                length,
                ProtFlags::READ,
                MapFlags::SHARED,
                memory,
                0,
            )
        }
        .map_err(|error| error.to_string())?;
        Ok(Self {
            map: NonNull::new(map).ok_or("the memory did not map")?,
            length,
        })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping holds `length` bytes while `self` lives.
        unsafe { std::slice::from_raw_parts(self.map.as_ptr().cast::<u8>(), self.length) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: `new` mapped these `length` bytes, and no slice of them outlives `self`.
        let _ = unsafe { rustix::mm::munmap(self.map.as_ptr(), self.length) };
    }
}

struct Copied {
    monitor: Monitor,
    segment: shm::Seg,
    pixmap: Option<(xproto::Pixmap, xproto::Gcontext)>,
    mapping: Mapping,
    _memory: OwnedFd,
}

impl Copied {
    fn new(screen: &Screen, monitor: Monitor) -> Result<Self, String> {
        let length = monitor.pixels() * 4;
        let memory = rustix::fs::memfd_create("kodosi-screen", MemfdFlags::CLOEXEC)
            .map_err(|error| error.to_string())?;
        rustix::fs::ftruncate(
            &memory,
            u64::try_from(length).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        let mapping = Mapping::new(&memory, length)?;
        let x = &screen.x;
        let segment = x.generate_id().map_err(problem)?;
        let given = memory.try_clone().map_err(|error| error.to_string())?;
        x.shm_attach_fd(segment, given, false).map_err(problem)?;
        let pixmap = if screen.shared_pixmaps {
            let pixmap = x.generate_id().map_err(problem)?;
            x.shm_create_pixmap(
                pixmap,
                screen.drawable,
                monitor.width,
                monitor.height,
                screen.depth,
                segment,
                0,
            )
            .map_err(problem)?;
            let drawing = x.generate_id().map_err(problem)?;
            x.create_gc(
                drawing,
                pixmap,
                &CreateGCAux::new()
                    .subwindow_mode(SubwindowMode::INCLUDE_INFERIORS)
                    .graphics_exposures(0),
            )
            .map_err(problem)?;
            Some((pixmap, drawing))
        } else {
            None
        };
        let copied = Self {
            monitor,
            segment,
            pixmap,
            mapping,
            _memory: memory,
        };
        copied.take(
            screen,
            &[Rectangle {
                x: monitor.x,
                y: monitor.y,
                width: monitor.width,
                height: monitor.height,
            }],
        )?;
        Ok(copied)
    }

    fn take(&self, screen: &Screen, changed: &[Rectangle]) -> Result<(), String> {
        let x = &screen.x;
        let parts: Vec<Rectangle> = changed
            .iter()
            .filter_map(|rectangle| within(*rectangle, self.monitor))
            .collect();
        if parts.is_empty() {
            return Ok(());
        }
        if let Some((pixmap, drawing)) = self.pixmap {
            for part in &parts {
                x.copy_area(
                    screen.drawable,
                    pixmap,
                    drawing,
                    part.x,
                    part.y,
                    part.x - self.monitor.x,
                    part.y - self.monitor.y,
                    part.width,
                    part.height,
                )
                .map_err(problem)?;
            }
            x.get_input_focus()
                .map_err(problem)?
                .reply()
                .map_err(problem)?;
            return Ok(());
        }
        let top = parts.iter().map(|part| part.y).min().unwrap_or_default();
        let bottom = parts
            .iter()
            .map(|part| i32::from(part.y) + i32::from(part.height))
            .max()
            .unwrap_or_default();
        let rows = u16::try_from(bottom - i32::from(top)).map_err(|error| error.to_string())?;
        let offset = u32::try_from(
            usize::try_from(top - self.monitor.y).map_err(|error| error.to_string())?
                * usize::from(self.monitor.width)
                * 4,
        )
        .map_err(|error| error.to_string())?;
        x.shm_get_image(
            screen.drawable,
            self.monitor.x,
            top,
            self.monitor.width,
            rows,
            u32::MAX,
            ImageFormat::Z_PIXMAP.into(),
            self.segment,
            offset,
        )
        .map_err(problem)?
        .reply()
        .map_err(problem)?;
        Ok(())
    }

    fn free(&self, x: &RustConnection) {
        if let Some((pixmap, drawing)) = self.pixmap {
            drop(x.free_gc(drawing));
            drop(x.free_pixmap(pixmap));
        }
        drop(x.shm_detach(self.segment));
    }
}

fn within(changed: Rectangle, monitor: Monitor) -> Option<Rectangle> {
    let left = i32::from(changed.x).max(i32::from(monitor.x));
    let top = i32::from(changed.y).max(i32::from(monitor.y));
    let right = (i32::from(changed.x) + i32::from(changed.width))
        .min(i32::from(monitor.x) + i32::from(monitor.width));
    let bottom = (i32::from(changed.y) + i32::from(changed.height))
        .min(i32::from(monitor.y) + i32::from(monitor.height));
    Some(Rectangle {
        x: i16::try_from(left).ok()?,
        y: i16::try_from(top).ok()?,
        width: u16::try_from(right - left)
            .ok()
            .filter(|width| *width > 0)?,
        height: u16::try_from(bottom - top)
            .ok()
            .filter(|height| *height > 0)?,
    })
}

struct Taking {
    screen: Screen,
    copied: Copied,
    shared: Arc<Shared>,
    wanted: Wanted,
    resizer: Resizer,
    scaled: Vec<u8>,
    damaged: bool,
    changed: f64,
    waiting: bool,
    encoded_at: Option<Instant>,
}

impl Taking {
    fn new(screen: Screen, wanted: Wanted, shared: Arc<Shared>) -> Result<Self, String> {
        let copied = Copied::new(&screen, wanted.monitor)?;
        Ok(Self {
            screen,
            copied,
            shared,
            wanted,
            resizer: Resizer::new(),
            scaled: Vec::new(),
            damaged: false,
            changed: 1.0,
            waiting: true,
            encoded_at: None,
        })
    }

    fn run(
        mut self,
        frames: &Frames,
        events: &mpsc::UnboundedSender<Event>,
        mut pointing: Pointing,
    ) {
        if self.wanted.window.is_none() && frames.showing() {
            pointing.learn(&self.screen.x);
        }
        let failed = loop {
            if self.shared.stopping() {
                break None;
            }
            if !frames.showing() {
                std::thread::sleep(POINTER_EVERY);
                continue;
            }
            if self.shared.fresh.swap(false, Ordering::Relaxed)
                && let Err(problem) = self.follow()
            {
                break Some(problem);
            }
            let refused = loop {
                match self.screen.x.poll_for_event() {
                    Ok(Some(Happened::DamageNotify(_))) => self.damaged = true,
                    Ok(Some(Happened::XfixesCursorNotify(_))) => pointing.learn(&self.screen.x),
                    Ok(Some(Happened::Error(error))) => break Some(format!("{error:?}")),
                    Ok(Some(_)) => {}
                    Ok(None) => break None,
                    Err(error) => {
                        return drop(events.send(Event::Failed(frames.generation, problem(error))));
                    }
                }
            };
            if let Some(error) = refused {
                break Some(problem(error));
            }
            if self.wanted.window.is_none() {
                pointing.look(&self.screen.x, self.screen.drawable, self.wanted.monitor);
            }
            let due = self.due();
            if (self.damaged || self.waiting) && due.is_zero() {
                if self.damaged
                    && let Err(problem) = self.take()
                {
                    break Some(problem);
                }
                if self.waiting {
                    self.encode(frames);
                }
            }
            if self.screen.x.flush().is_err() {
                break Some("the X server went away".to_owned());
            }
            let wait = if self.damaged || self.waiting {
                due.min(POINTER_EVERY)
            } else {
                POINTER_EVERY
            };
            let mut fds = [PollFd::new(self.screen.x.stream(), PollFlags::IN)];
            let timeout = Timespec::try_from(wait).unwrap_or(Timespec {
                tv_sec: 0,
                tv_nsec: 16_000_000,
            });
            let _ = rustix::event::poll(&mut fds, Some(&timeout));
        };
        self.copied.free(&self.screen.x);
        drop(self.screen.x.screensaver_suspend(0));
        drop(self.screen.x.flush());
        if let Some(problem) = failed {
            drop(events.send(Event::Failed(frames.generation, problem)));
        }
    }

    fn follow(&mut self) -> Result<(), String> {
        let wanted = self.shared.wanted();
        if wanted.monitor != self.copied.monitor {
            let copied = Copied::new(&self.screen, wanted.monitor)?;
            std::mem::replace(&mut self.copied, copied).free(&self.screen.x);
        }
        self.wanted = wanted;
        self.changed = 1.0;
        self.waiting = true;
        Ok(())
    }

    fn due(&self) -> Duration {
        self.encoded_at.map_or(Duration::ZERO, |at| {
            FRAME_INTERVAL.saturating_sub(at.elapsed())
        })
    }

    fn take(&mut self) -> Result<(), String> {
        self.damaged = false;
        let changed = self.screen.damaged()?;
        self.copied.take(&self.screen, &changed)?;
        let monitor = self.wanted.monitor;
        let (shown, _) = frames::crop(self.wanted.region, monitor.size(), monitor.size());
        let area = |part: &Crop| part.width * part.height;
        let share: f64 = changed
            .iter()
            .filter_map(|rectangle| within(*rectangle, monitor))
            .filter_map(|part| {
                overlap(
                    &Crop {
                        left: f64::from(part.x - monitor.x),
                        top: f64::from(part.y - monitor.y),
                        width: f64::from(part.width),
                        height: f64::from(part.height),
                    },
                    &shown,
                )
            })
            .map(|part| area(&part))
            .sum::<f64>()
            / area(&shown).max(1.0);
        if share > 0.0 {
            self.changed = (self.changed + share).min(1.0);
            self.waiting = true;
        }
        Ok(())
    }

    fn encode(&mut self, frames: &Frames) {
        self.encoded_at = Some(Instant::now());
        let monitor = self.copied.monitor;
        let (width, height) = (u32::from(monitor.width), u32::from(monitor.height));
        let target = (self.wanted.width, self.wanted.height);
        let (crop, region) = frames::crop(self.wanted.region, monitor.size(), monitor.size());
        let pixels = self.copied.mapping.bytes();
        let picture = if region.is_none() && target == (width, height) {
            Some(pixels)
        } else {
            frames::scale(
                pixels,
                (width, height),
                crop,
                target,
                &mut self.resizer,
                &mut self.scaled,
            )
            .then_some(self.scaled.as_slice())
        };
        if let Some(bgra) = picture {
            frames.encode(
                Picture::Pixels {
                    bgra,
                    width: usize::try_from(target.0).unwrap_or_default(),
                    height: usize::try_from(target.1).unwrap_or_default(),
                },
                region,
                std::mem::take(&mut self.changed),
            );
            self.waiting = false;
        }
    }
}

fn overlap(one: &Crop, other: &Crop) -> Option<Crop> {
    let left = one.left.max(other.left);
    let top = one.top.max(other.top);
    let right = (one.left + one.width).min(other.left + other.width);
    let bottom = (one.top + one.height).min(other.top + other.height);
    (left < right && top < bottom).then_some(Crop {
        left,
        top,
        width: right - left,
        height: bottom - top,
    })
}

struct Pointing {
    cursor: crate::common::Cursor,
    hand: Arc<Hand>,
    shape: Option<u64>,
    untold: Option<Shape>,
}

impl Pointing {
    fn new(say: mpsc::Sender<Bytes>, generation: u64, hand: Arc<Hand>) -> Self {
        Self {
            cursor: crate::common::Cursor::new(say, generation),
            hand,
            shape: None,
            untold: None,
        }
    }

    fn learn(&mut self, x: &RustConnection) {
        let Some(image) = x
            .xfixes_get_cursor_image()
            .ok()
            .and_then(|asked| asked.reply().ok())
        else {
            return;
        };
        let (width, height) = (image.width, image.height);
        if width == 0 || height == 0 || width > LARGEST_POINTER || height > LARGEST_POINTER {
            self.shape = None;
            self.untold = None;
            return;
        }
        let rgba: Vec<u8> = image
            .cursor_image
            .iter()
            .flat_map(|pixel| {
                let [blue, green, red, alpha] = pixel.to_le_bytes();
                [
                    unpremultiplied(red, alpha),
                    unpremultiplied(green, alpha),
                    unpremultiplied(blue, alpha),
                    alpha,
                ]
            })
            .collect();
        let id = crate::common::shape_id((&rgba, width, height, image.xhot, image.yhot));
        self.shape = Some(id);
        self.untold = if self.cursor.knows(id) {
            None
        } else {
            let Some(png) = png(&rgba, u32::from(width), u32::from(height)) else {
                self.shape = None;
                self.untold = None;
                return;
            };
            Some(Shape {
                id,
                png: STANDARD.encode(png),
                x: f64::from(image.xhot),
                y: f64::from(image.yhot),
                width: f64::from(width),
                height: f64::from(height),
            })
        };
    }

    fn look(&mut self, x: &RustConnection, root: Window, monitor: Monitor) {
        if self.untold.is_some() && self.cursor.send_shape(|| self.untold.take()).is_none() {
            return;
        }
        let Some(at) = x
            .query_pointer(root)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .filter(|at| at.same_screen)
        else {
            return;
        };
        self.hand
            .shown((f64::from(at.root_x), f64::from(at.root_y)));
        let (left, top) = monitor.origin();
        let (width, height) = monitor.size();
        let (across, down) = (f64::from(at.root_x) - left, f64::from(at.root_y) - top);
        let pointer = self
            .shape
            .filter(|_| (0.0..width).contains(&across) && (0.0..height).contains(&down))
            .map(|shape| Pointer {
                x: across,
                y: down,
                shape,
            });
        self.cursor.show(pointer);
    }
}
