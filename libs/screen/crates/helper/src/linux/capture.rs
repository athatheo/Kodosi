use std::{cell::RefCell, os::fd::OwnedFd, rc::Rc, sync::Arc, thread::JoinHandle};

use pipewire::{
    self as pw,
    spa::{self, param::ParamType, pod::Pod},
    stream::{StreamFlags, StreamRc, StreamState},
};
use stream::Region;

use super::{
    drawing::{Drawing, Pointing, Transfer},
    hand::Hand,
    params::{LINEAR, format, metas},
    wayland::Steps,
};
use crate::common::{Cursor, Frames, Places};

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

type Order = Box<dyn FnOnce(&mut Stage) + Send>;

/// The thread that has the connection to PipeWire.
pub(super) struct Video {
    orders: pw::channel::Sender<Order>,
    thread: Option<JoinHandle<()>>,
}

impl Video {
    pub(super) fn open(
        remote: OwnedFd,
        places: Places,
        desktop: Steps,
        hand: Arc<Hand>,
    ) -> Option<Self> {
        let (orders, taken) = pw::channel::channel();
        let thread = std::thread::Builder::new()
            .name("kodosi-screen-video".to_owned())
            .spawn(move || {
                if let Err(problem) = work(remote, taken, places, &desktop, hand) {
                    ended(&desktop, problem.to_owned());
                }
            })
            .ok()?;
        Some(Self {
            orders,
            thread: Some(thread),
        })
    }

    fn order(&self, order: impl FnOnce(&mut Stage) + Send + 'static) {
        drop(self.orders.send(Box::new(order)));
    }

    pub(super) fn show(&self, wanted: Wanted, frames: Arc<Frames>) {
        self.order(move |stage| stage.show(wanted, frames));
    }

    pub(super) fn point(&self, at: (f64, f64)) {
        self.order(move |stage| {
            if let Some(shown) = &stage.shown {
                shown.drawing.borrow().pointer.place(at);
            }
        });
    }

    pub(super) fn redraw(&self) {
        self.order(|stage| {
            if let Some(shown) = &stage.shown {
                shown.change(Drawing::redraw);
            }
        });
    }

    pub(super) fn hide(&self) {
        self.order(|stage| stage.shown = None);
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.order(|stage| {
            stage.shown = None;
            stage.main.quit();
        });
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

fn ended(desktop: &Steps, problem: String) {
    drop(desktop.send(Box::new(|desktop| desktop.ended(Some(problem)))));
}

fn work(
    remote: OwnedFd,
    taken: pw::channel::Receiver<Order>,
    places: Places,
    desktop: &Steps,
    hand: Arc<Hand>,
) -> Result<(), &'static str> {
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None).map_err(|_| "PipeWire did not start")?;
    let context = pw::context::ContextRc::new(&main, None).map_err(|_| "PipeWire did not start")?;
    let core = context
        .connect_fd_rc(remote, None)
        .map_err(|_| "PipeWire did not connect")?;
    let ended = core
        .add_listener_local()
        .error({
            let (main, desktop) = (main.clone(), desktop.clone());
            move |id, _, _, problem| {
                if id == pw::core::PW_ID_CORE {
                    ended(&desktop, problem.to_owned());
                    main.quit();
                }
            }
        })
        .register();
    let stage = Rc::new(RefCell::new(Stage {
        main: main.clone(),
        core: core.clone(),
        shown: None,
        places,
        desktop: desktop.clone(),
        hand,
    }));
    let orders = taken.attach(main.loop_(), {
        let stage = Rc::clone(&stage);
        move |order: Order| order(&mut stage.borrow_mut())
    });
    main.run();
    // PipeWire requires releasing each stream before its core and each listener before its object.
    stage.borrow_mut().shown = None;
    drop(orders);
    drop(ended);
    Ok(())
}

struct Stage {
    main: pw::main_loop::MainLoopRc,
    core: pw::core::CoreRc,
    shown: Option<Shown>,
    places: Places,
    desktop: Steps,
    hand: Arc<Hand>,
}

impl Stage {
    fn show(&mut self, wanted: Wanted, frames: Arc<Frames>) {
        if let Some(shown) = self.shown.as_ref().filter(|now| now.node == wanted.node) {
            shown.want(wanted, frames);
            return;
        }
        self.shown = None;
        let pointing = Pointing {
            cursor: Cursor::new(Arc::clone(&self.places), frames.generation),
            hand: Arc::clone(&self.hand),
            shape: None,
        };
        let output = Arc::clone(&frames);
        match Shown::start(&self.core, wanted, frames, pointing, self.desktop.clone()) {
            Ok(shown) => self.shown = Some(shown),
            Err(problem) => output.failed(problem),
        }
    }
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
        desktop: Steps,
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
        let drawing = Rc::new(RefCell::new(Drawing::new(
            wanted, frames, pointing, desktop,
        )));
        let listener = stream
            .add_local_listener_with_user_data(Rc::clone(&drawing))
            .state_changed(|_, drawing, _, state| {
                if let StreamState::Error(problem) = state {
                    drawing.borrow().frames.failed(problem);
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
        .frames
        .failed("PipeWire could not switch to shared memory".to_owned());
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.drawing.borrow_mut().release(&self.stream);
        drop(self.stream.disconnect());
    }
}
