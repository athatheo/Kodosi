use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::Bytes;
use serde_json::json;
use stream::{
    Ask, Decoder, Encoded, EncoderCommand, Flow, Format, FrameKind, HOPELESS, Pacer, Size, Viewing,
    viewer::{self, Frame, MouseAction, MouseButton},
};
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::{
    Error,
    devtools::Answer,
    driver::{self, Driver},
    engine::{ATTACH_LIMIT, Engine, Opening},
    host::{AdblockConfig, AdblockControl},
    input,
    link::{EncodedFrame, EngineTab, MOST_ICON, ToEngine},
    message::{
        Act, Chooser, Dialog, Download, Input, Menu, MenuContext, MenuItem, Pointer, State, Tab,
        ToViewer, ToWindow, Viewer,
    },
};

const EVENTS: usize = 1024;
const POINTER_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);
const SOUND_LIFETIME: Duration = Duration::from_millis(40);
const TICK: Duration = Duration::from_millis(100);
const SLEEP_AFTER: Duration = Duration::from_mins(10);
const RETRY_CAPTURE: Duration = Duration::from_secs(1);
const ANSWER_LIMIT: Duration = Duration::from_secs(1);
const SIZES: std::ops::RangeInclusive<u32> = 100..=4096;
const NARROWEST: u32 = 500;
const MOST_PICTURE: (u16, u16) = if cfg!(target_os = "macos") {
    (4096, 2304)
} else {
    (3840, 2160)
};
const MOST_DOWNLOADS: usize = 16;
const MOST_TEXT: usize = 1024 * 1024;
const MOST_LINE: usize = 1024;
const MOST_ADDRESS: usize = 8 * 1024;
const MOST_MESSAGE: usize = 16 * 1024;
const MOST_ITEMS: usize = 1000;
const CONTEXT_MENU: u32 = u32::MAX;
const COPY_SELECTION: u32 = 0;
const COPY_LINK: u32 = 1;
const BLANK: &str = "about:blank";
static SEATS: AtomicU64 = AtomicU64::new(1);

pub(crate) const FIRST_SIZE: Size = Size {
    width: 1280,
    height: 720,
    scale: 1.0,
};

pub(crate) enum Event {
    Join {
        viewer: Viewer,
        seat: u64,
        open: oneshot::Sender<()>,
        mailbox: Arc<Mailbox>,
    },
    Message {
        viewer: String,
        seat: u64,
        message: ToWindow,
    },
    Leave {
        viewer: String,
        seat: u64,
    },
    Driven {
        acting: bool,
        ready: oneshot::Sender<()>,
    },
    Close,
    Frame(EncodedFrame),
    Sound(stream::sound::Packet, Instant),
    Still(Encoded),
    CaptureFailed,
    RefreshLayer,
    NoLayer,
    Answered,
    RefreshTabs,
    Tabs {
        tabs: Vec<EngineTab>,
        active: Option<i64>,
    },
    Shape(String),
    Menu {
        tab: i64,
        frame: i64,
        menu: u32,
        items: Vec<MenuItem>,
    },
    Context {
        selection: String,
        link: Option<String>,
    },
    Copied(String),
    Icon {
        tab: i64,
        png: String,
    },
    Dialog {
        tab: i64,
        dialog: Dialog,
    },
    DialogClosed {
        tab: i64,
    },
    Chooser {
        session: String,
        node: i64,
        several: bool,
    },
    PageFile {
        path: PathBuf,
        reply: oneshot::Sender<Option<String>>,
    },
    DownloadBegan {
        guid: String,
        name: String,
    },
    DownloadEnded {
        guid: String,
        done: bool,
    },
    Delivered {
        guid: String,
        path: Option<PathBuf>,
    },
}

impl Event {
    pub(crate) const fn ordered(&self) -> bool {
        matches!(
            self,
            Self::DownloadBegan { .. }
                | Self::DownloadEnded { .. }
                | Self::Dialog { .. }
                | Self::DialogClosed { .. }
        )
    }

    pub(crate) const fn must_arrive(&self) -> bool {
        matches!(
            self,
            Self::CaptureFailed | Self::RefreshLayer | Self::NoLayer
        )
    }
}

#[derive(Clone)]
pub struct Window {
    driver: Arc<Driver>,
    events: mpsc::Sender<Event>,
    state: watch::Receiver<State>,
    open: watch::Receiver<bool>,
    used: watch::Receiver<Option<Instant>>,
    emptied: Arc<AtomicBool>,
    watched: watch::Receiver<bool>,
    restarted: Arc<AtomicBool>,
}

impl Window {
    pub async fn watch(&self, viewer: Viewer) -> Result<Pipe, Error> {
        let (open, closed) = oneshot::channel();
        let mailbox = Arc::new(Mailbox::default());
        let id = viewer.id.clone();
        let seat = SEATS.fetch_add(1, Ordering::Relaxed);
        self.events
            .send(Event::Join {
                viewer,
                seat,
                open,
                mailbox: Arc::clone(&mailbox),
            })
            .await
            .map_err(|_| Error::Stopped)?;
        Ok(Pipe {
            viewer: id,
            seat,
            closed,
            mailbox,
            events: self.events.clone(),
        })
    }

    pub async fn page_file(&self, path: PathBuf) -> Option<String> {
        let (reply, answer) = oneshot::channel();
        self.events
            .send(Event::PageFile { path, reply })
            .await
            .ok()?;
        answer.await.ok().flatten()
    }

    pub fn driver(&self) -> &Driver {
        &self.driver
    }

    pub fn state(&self) -> watch::Receiver<State> {
        self.state.clone()
    }

    pub fn is_open(&self) -> bool {
        *self.open.borrow()
    }

    pub async fn closed(&self) {
        let mut open = self.open.clone();
        drop(open.wait_for(|open| !open).await);
    }

    pub fn emptied(&self) -> bool {
        self.emptied.load(Ordering::Acquire)
    }

    pub fn restarted(&self) -> bool {
        self.restarted.load(Ordering::Acquire)
    }

    pub fn is_watched(&self) -> bool {
        *self.watched.borrow()
    }

    pub fn watched(&self) -> watch::Receiver<bool> {
        self.watched.clone()
    }

    pub fn used(&self) -> watch::Receiver<Option<Instant>> {
        self.used.clone()
    }

    pub fn used_at(&self) -> Option<Instant> {
        *self.used.borrow()
    }

    pub async fn driven(&self, acting: bool) {
        let (ready, heard) = oneshot::channel();
        if self
            .events
            .send(Event::Driven { acting, ready })
            .await
            .is_ok()
        {
            drop(heard.await);
        }
    }

    pub async fn close(&self) {
        drop(self.events.send(Event::Close).await);
    }

    pub(crate) async fn restart(&self) {
        self.restarted.store(true, Ordering::Release);
        self.close().await;
    }
}

pub struct Pipe {
    viewer: String,
    seat: u64,
    closed: oneshot::Receiver<()>,
    mailbox: Arc<Mailbox>,
    events: mpsc::Sender<Event>,
}

#[derive(Default)]
pub(crate) struct Mailbox {
    pub(crate) pictures: viewer::Pictures,
    waiting: Mutex<MailboxContents>,
    ready: Notify,
}

#[derive(Default)]
struct MailboxContents {
    state: Option<ToViewer>,
    sound: VecDeque<(Instant, Bytes)>,
    after_motion: bool,
    after_sound: bool,
}

impl MailboxContents {
    fn take_sound(&mut self) -> Option<Bytes> {
        while let Some((at, message)) = self.sound.pop_front() {
            if at.elapsed() <= SOUND_LIFETIME {
                self.after_sound = true;
                return Some(message);
            }
        }
        None
    }
}

impl Mailbox {
    fn silence(&self) {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sound
            .clear();
    }

    fn listen(&self, message: Bytes, at: Instant) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = &mut waiting.sound;
        if queue.len() == stream::sound::MAX_QUEUED {
            queue.pop_front();
        }
        queue.push_back((at, message));
        drop(waiting);
        self.ready.notify_one();
    }

    fn picture(&self, message: Bytes) -> bool {
        if !self.pictures.push(message) {
            return false;
        }
        self.ready.notify_one();
        true
    }

    fn put(&self, mut state: State) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ToViewer::State(earlier)) = waiting.state.take() {
            if state.copied.is_none() {
                state.copied = earlier.copied;
            }
            for (tab, icon) in earlier.icons {
                state.icons.entry(tab).or_insert(icon);
            }
        }
        waiting.state = Some(ToViewer::State(Box::new(state)));
        drop(waiting);
        self.ready.notify_one();
    }

    fn motion(&self, pointer: &Pointer) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let pointers = match waiting
            .state
            .get_or_insert_with(|| ToViewer::Motion { motion: Vec::new() })
        {
            ToViewer::State(state) => &mut state.pointers,
            ToViewer::Motion { motion } => motion,
        };
        if let Some(old) = pointers.iter_mut().find(|old| old.viewer == pointer.viewer) {
            old.clone_from(pointer);
        } else {
            pointers.push(pointer.clone());
        }
        drop(waiting);
        self.ready.notify_one();
    }

    fn next(&self) -> Option<Bytes> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(waiting.state, Some(ToViewer::State(_))) {
            if !waiting.after_sound
                && let Some(sound) = waiting.take_sound()
            {
                return Some(sound);
            }
            if (waiting.after_motion || waiting.state.is_none())
                && let Some(frame) = self.pictures.take()
            {
                waiting.after_motion = false;
                waiting.after_sound = false;
                return Some(frame);
            }
        }
        let Some(update) = waiting.state.take() else {
            return waiting.take_sound();
        };
        waiting.after_motion = matches!(update, ToViewer::Motion { .. });
        waiting.after_sound = false;
        drop(waiting);
        Some(update.encode())
    }

    #[cfg(test)]
    fn take(&self) -> Option<ToViewer> {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .state
            .take()
    }
}

impl Pipe {
    pub async fn send(&self, message: &[u8]) -> Result<(), Error> {
        let message = ToWindow::decode(message).map_err(|_| Error::Malformed)?;
        self.events
            .send(Event::Message {
                viewer: self.viewer.clone(),
                seat: self.seat,
                message,
            })
            .await
            .map_err(|_| Error::Stopped)
    }

    pub async fn receive(&mut self) -> Option<Bytes> {
        loop {
            if !matches!(
                self.closed.try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            ) {
                return None;
            }
            if let Some(message) = self.mailbox.next() {
                return Some(message);
            }
            tokio::select! {
                () = self.mailbox.ready.notified() => {}
                _ = &mut self.closed => return None,
            }
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let viewer = std::mem::take(&mut self.viewer);
        let seat = self.seat;
        let events = self.events.clone();
        if events
            .try_send(Event::Leave {
                viewer: viewer.clone(),
                seat,
            })
            .is_err()
        {
            tokio::spawn(async move {
                drop(events.send(Event::Leave { viewer, seat }).await);
            });
        }
    }
}

pub(crate) fn open(
    engine: Arc<Engine>,
    address: &str,
    folder: PathBuf,
    adblock: Arc<AdblockControl>,
) -> Result<Window, Error> {
    let driver = driver::Listener::bind()?;
    let (events_in, events) = mpsc::channel(EVENTS);
    let id = engine.open_window(address, FIRST_SIZE, events_in.clone());
    let adblock_watch = adblock.watch();
    let initial_adblock = adblock_watch.borrow().state_for(Some(address));
    let (state_in, state) = watch::channel(State {
        width: FIRST_SIZE.width,
        height: FIRST_SIZE.height,
        adblock: initial_adblock,
        ..State::default()
    });
    let (open_in, open) = watch::channel(true);
    let (used_in, used) = watch::channel(None);
    let (watched_in, watched) = watch::channel(false);
    let driver = Arc::new(driver.serve(Arc::clone(&engine), id, open.clone()));
    let window = Window {
        driver,
        events: events_in,
        state,
        open,
        used,
        emptied: Arc::default(),
        watched,
        restarted: Arc::default(),
    };
    let emptied = Arc::clone(&window.emptied);
    let stopped = engine.stopped();
    let live = Live::new(
        engine,
        id,
        folder,
        state_in,
        used_in,
        window.events.downgrade(),
        adblock,
        adblock_watch,
    );
    tokio::spawn(async move {
        emptied.store(
            live.run(events, stopped, watched_in).await,
            Ordering::Release,
        );
        open_in.send_replace(false);
    });
    Ok(window)
}

struct Seat {
    viewer: Viewer,
    number: u64,
    _open: oneshot::Sender<()>,
    mailbox: Arc<Mailbox>,
    size: Option<Size>,
    watching: Option<Watching>,
    decoders: Vec<Decoder>,
    anchors: bool,
    still_since: Option<Instant>,
    listener: Option<(u32, Instant)>,
}

impl Seat {
    fn hosts_layer(&self) -> bool {
        self.watching == Some(Watching::Layer)
    }

    fn send(&self, codec: stream::Codec, message: Bytes) -> bool {
        if message.first() == Some(&stream::detail::MESSAGE)
            && !self.decoders.iter().any(|d| d.detail)
        {
            return false;
        }
        codec.decoded_by(&self.decoders) && self.mailbox.picture(message)
    }

    fn viewing(&self) -> Option<Viewing<'_>> {
        (self.watching == Some(Watching::Video)).then_some(Viewing {
            decoders: &self.decoders,
            anchors: self.anchors,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watching {
    Video,
    Layer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Feed {
    Off,
    Current,
    Retired,
}

impl Feed {
    fn for_tab(tab: Option<i64>) -> Self {
        if tab.is_some() {
            Self::Current
        } else {
            Self::Off
        }
    }

    fn retire(&mut self) {
        if *self == Self::Current {
            *self = Self::Retired;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Coming,
    Shows(u32),
    Missing,
}

fn queued(seats: &HashMap<String, Seat>, viewer: &str) -> usize {
    seats
        .get(viewer)
        .map_or(0, |seat| seat.mailbox.pictures.queued())
}

fn free(seats: &mut HashMap<String, Seat>, viewer: &str, number: u64) -> Option<Seat> {
    let taken = seats.get(viewer).is_some_and(|seat| seat.number == number);
    taken.then(|| seats.remove(viewer)).flatten()
}

struct OpenMenu {
    tab: i64,
    frame: i64,
    menu: u32,
}

struct Waiting {
    seat: u64,
    person: String,
    chooser: Chooser,
    session: String,
    node: i64,
    files: HashMap<String, PathBuf>,
}

fn file_key() -> Option<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).ok()?;
    Some(format!("{:032x}", u128::from_ne_bytes(random)))
}

impl Waiting {
    fn offer(&mut self, path: PathBuf) -> Option<String> {
        if self.files.len() >= MOST_ITEMS || path.to_str().is_none() {
            return None;
        }
        let key = file_key()?;
        self.files.insert(key.clone(), path);
        Some(key)
    }

    fn selected(&self, keys: &[String]) -> Option<Vec<&Path>> {
        if keys.len() > self.files.len() || (!self.chooser.several && keys.len() > 1) {
            return None;
        }
        let mut seen = HashSet::new();
        keys.iter()
            .map(|key| {
                if !seen.insert(key) {
                    return None;
                }
                self.files.get(key).map(PathBuf::as_path)
            })
            .collect()
    }
}

struct Context {
    selection: String,
    link: Option<String>,
}

enum Selection {
    New(Option<Opening>),
    Tab { id: i64, sent: bool },
}

enum Navigation {
    Open(String),
    Reload,
}

struct Control {
    viewer: String,
    selection: Option<Selection>,
    deadline: tokio::time::Instant,
    navigation: Option<Navigation>,
}

impl Control {
    fn of(viewer: &str) -> Self {
        Self {
            viewer: viewer.to_owned(),
            selection: None,
            deadline: tokio::time::Instant::now(),
            navigation: None,
        }
    }
}

struct Copied {
    viewer: String,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Actor {
    Person,
    Agent,
}

struct Live {
    engine: Arc<Engine>,
    id: i64,
    folder: PathBuf,
    flow: Flow,
    pacer: Pacer,
    seats: HashMap<String, Seat>,
    state: State,
    published: watch::Sender<State>,
    used: watch::Sender<Option<Instant>>,
    dirty: bool,
    moved: HashSet<String>,
    next_motion: Instant,
    size: Size,
    reported: Vec<EngineTab>,
    active: Option<i64>,
    capturing: Feed,
    format: Format,
    retry_view: bool,
    retry_bitrate: bool,
    capture_failed_at: Option<Instant>,
    layering: Feed,
    layer: Layer,
    layer_revision: u32,
    next_frame: u32,
    next_sound: u32,
    sound: Option<u32>,
    sent_sound: Option<u32>,
    used_at: Instant,
    control: Option<Control>,
    device: input::Device,
    actor: Actor,
    answer: Option<Answer>,
    answering: bool,
    events: mpsc::WeakSender<Event>,
    copied: Option<Copied>,
    icons: BTreeMap<String, String>,
    new_icons: BTreeMap<String, String>,
    open_menu: Option<OpenMenu>,
    context: Option<Context>,
    dialogs: Vec<(i64, Dialog)>,
    chooser: Option<Waiting>,
    downloads: HashMap<String, usize>,
    may_download: bool,
    adblock_control: Arc<AdblockControl>,
    adblock: watch::Receiver<AdblockConfig>,
}

impl Live {
    #[allow(clippy::too_many_arguments)]
    fn new(
        engine: Arc<Engine>,
        id: i64,
        folder: PathBuf,
        published: watch::Sender<State>,
        used: watch::Sender<Option<Instant>>,
        events: mpsc::WeakSender<Event>,
        adblock_control: Arc<AdblockControl>,
        adblock: watch::Receiver<AdblockConfig>,
    ) -> Self {
        let state = published.borrow().clone();
        let now = Instant::now();
        Self {
            engine,
            id,
            folder,
            flow: Flow::new(),
            pacer: Pacer::new(now),
            seats: HashMap::new(),
            state,
            published,
            used,
            dirty: false,
            moved: HashSet::new(),
            next_motion: now,
            size: FIRST_SIZE,
            reported: Vec::new(),
            active: None,
            capturing: Feed::Off,
            format: Format::default(),
            retry_view: false,
            retry_bitrate: false,
            capture_failed_at: None,
            layering: Feed::Off,
            layer: Layer::Coming,
            layer_revision: 0,
            next_frame: 0,
            next_sound: 0,
            sound: None,
            sent_sound: None,
            used_at: now,
            control: None,
            device: input::Device::default(),
            actor: Actor::Person,
            answer: None,
            answering: false,
            events,
            copied: None,
            icons: BTreeMap::new(),
            new_icons: BTreeMap::new(),
            open_menu: None,
            context: None,
            dialogs: Vec::new(),
            chooser: None,
            downloads: HashMap::new(),
            may_download: true,
            adblock_control,
            adblock,
        }
    }

    async fn run(
        mut self,
        mut events: mpsc::Receiver<Event>,
        mut stopped: watch::Receiver<bool>,
        watched: watch::Sender<bool>,
    ) -> bool {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut emptied = false;
        loop {
            tokio::select! {
                event = events.recv() => {
                    let Some(event) = event else { break };
                    if matches!(event, Event::Close) {
                        break;
                    }
                    emptied = self.handle(event).await;
                    if emptied {
                        break;
                    }
                }
                Ok(()) = self.adblock.changed() => {
                    if self.sync_adblock() {
                        self.publish();
                    }
                }
                _ = async { tokio::time::sleep_until(self.next_motion.into()).await }, if !self.moved.is_empty() => {
                    self.publish_motion();
                }
                _ = tick.tick() => {
                    if self.tick() {
                        break;
                    }
                }
                _ = stopped.changed() => break,
            }
            let now_watched = self.watched();
            watched.send_if_modified(|current| {
                if *current == now_watched {
                    false
                } else {
                    *current = now_watched;
                    true
                }
            });
        }
        events.close();
        watched.send_replace(false);
        self.engine.command(ToEngine::Stop { window: self.id });
        self.engine
            .command(ToEngine::CloseWindow { window: self.id });
        self.engine.window_closed(self.id).await;
        emptied
    }

    fn tick(&mut self) -> bool {
        self.send_navigation();
        let now = Instant::now();
        if std::mem::take(&mut self.retry_view) {
            self.follow();
            self.update_capture();
        }
        if self
            .capture_failed_at
            .is_some_and(|at| now.duration_since(at) >= RETRY_CAPTURE)
        {
            self.capture_failed_at = None;
            self.update_capture();
        }
        let control = self.control.as_ref().map(|control| control.viewer.as_str());
        if self.flow.steer(control, now).is_some() || self.retry_bitrate {
            self.send_bitrate();
        }
        if let Some(pace) = self.pacer.settle(now) {
            self.engine.command(ToEngine::Encoder {
                window: self.id,
                command: EncoderCommand::Pace(pace),
            });
        }
        let mut hopeless = self.flow.hopeless(now);
        hopeless.extend(
            self.seats
                .iter()
                .filter(|(_, seat)| {
                    seat.still_since
                        .is_some_and(|since| now.duration_since(since) >= HOPELESS)
                })
                .map(|(viewer, _)| viewer.clone()),
        );
        if !hopeless.is_empty() {
            for viewer in hopeless {
                if let Some(left) = self.seats.remove(&viewer) {
                    self.gone(&left);
                }
            }
            self.update_capture();
            self.dirty = true;
        }
        let seats = &self.seats;
        for viewer in self.flow.unchanged(now, |viewer| queued(seats, viewer)) {
            if let Some(seat) = seats.get(&viewer) {
                seat.mailbox.picture(viewer::unchanged());
            }
        }
        self.ask_if_needed(now);
        if self.flow.has_held()
            && let Some(slot) = self.engine.command_slot()
        {
            slot.send(ToEngine::Encoder {
                window: self.id,
                command: EncoderCommand::Held(self.flow.held()),
            });
        }
        if self.dirty {
            self.publish();
        }
        !self.watched() && now.duration_since(self.used_at) >= SLEEP_AFTER
    }

    fn watched(&self) -> bool {
        !self.flow.is_empty() || self.seats.values().any(Seat::hosts_layer)
    }

    fn point(&mut self, viewer: &str, x: f64, y: f64) {
        let Some(seat) = self.seats.get(viewer) else {
            return;
        };
        if let Some(old) = self.state.pointers.iter_mut().find(|p| p.viewer == viewer) {
            if (old.x, old.y) == (x, y) {
                return;
            }
            (old.x, old.y) = (x, y);
        } else {
            self.state.pointers.push(Pointer {
                viewer: viewer.to_owned(),
                person: seat.viewer.person.clone(),
                name: seat.viewer.name.clone(),
                x,
                y,
            });
        }
        if !self.moved.contains(viewer)
            && self
                .seats
                .values()
                .any(|other| other.watching.is_some() && other.viewer.person != seat.viewer.person)
        {
            self.moved.insert(viewer.to_owned());
        }
    }

    fn forget_pointer(&mut self, viewer: &str) {
        self.state.pointers.retain(|p| p.viewer != viewer);
        self.moved.remove(viewer);
    }

    fn publish_motion(&mut self) {
        self.next_motion = Instant::now() + POINTER_INTERVAL;
        for pointer in self
            .state
            .pointers
            .iter()
            .filter(|p| self.moved.contains(&p.viewer))
        {
            for seat in self.seats.values() {
                if seat.watching.is_some() && seat.viewer.person != pointer.person {
                    seat.mailbox.motion(pointer);
                }
            }
        }
        self.moved.clear();
    }

    fn publish(&mut self) {
        self.dirty = false;
        self.moved.clear();
        self.published.send_replace(self.state.clone());
        let icons = std::mem::take(&mut self.new_icons);
        for seat in self.seats.values().filter(|seat| seat.watching.is_some()) {
            let mut state = self.state_for(&seat.viewer, seat.hosts_layer());
            state.icons.clone_from(&icons);
            seat.mailbox.put(state);
        }
        self.copied = None;
    }

    fn welcome(&self, viewer: &str) {
        if let Some(seat) = self.seats.get(viewer) {
            let mut state = self.state_for(&seat.viewer, seat.hosts_layer());
            state.icons.clone_from(&self.icons);
            seat.mailbox.put(state);
        }
    }

    fn state_for(&self, viewer: &Viewer, layer: bool) -> State {
        let pressed = self.in_control(&viewer.id);
        let mut state = self.state.clone();
        if let (Layer::Shows(context), true) = (self.layer, layer) {
            state.layer = Some(context);
            if !cfg!(target_os = "macos") {
                state.layer_process = self.engine.process;
                state.layer_revision = Some(self.layer_revision);
            }
        }
        state
            .pointers
            .retain(|pointer| pointer.person != viewer.person);
        state.menu.take_if(|menu| menu.viewer != viewer.id);
        state.copied = self
            .copied
            .as_ref()
            .filter(|copied| copied.viewer == viewer.id)
            .map(|copied| copied.text.clone());
        if pressed
            && let Some(waiting) = &self.chooser
            && self
                .seats
                .get(&viewer.id)
                .is_some_and(|seat| seat.number == waiting.seat)
        {
            state.chooser = Some(waiting.chooser.clone());
        }
        state
    }

    async fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Join {
                viewer,
                seat,
                open,
                mailbox,
            } => {
                let replaced = self.seats.insert(
                    viewer.id.clone(),
                    Seat {
                        viewer,
                        number: seat,
                        _open: open,
                        mailbox,
                        size: None,
                        watching: None,
                        decoders: Vec::new(),
                        anchors: false,
                        still_since: None,
                        listener: None,
                    },
                );
                if let Some(left) = replaced {
                    self.forget_pointer(&left.viewer.id);
                    if self.in_control(&left.viewer.id) {
                        self.interrupt_input();
                        self.control = Some(Control::of(&left.viewer.id));
                    }
                    self.flow.leave(&left.viewer.id);
                    self.update_capture();
                    self.dirty = true;
                }
            }
            Event::Message {
                viewer,
                seat,
                message,
            } => {
                if self
                    .seats
                    .get(&viewer)
                    .is_some_and(|current| current.number == seat)
                {
                    self.message(&viewer, message);
                }
            }
            Event::Leave { viewer, seat } => {
                if let Some(left) = free(&mut self.seats, &viewer, seat) {
                    self.flow.leave(&viewer);
                    self.update_capture();
                    self.gone(&left);
                    self.dirty = true;
                }
            }
            Event::Answered => {
                self.answering = false;
                self.follow();
            }
            Event::Driven { acting, ready } => {
                self.driven(acting);
                let _ = ready.send(());
            }
            Event::Close => {}
            Event::Frame(frame) => self.frame(frame),
            Event::Sound(packet, at) => {
                if self.sound == Some(packet.stream) && at.elapsed() <= SOUND_LIFETIME {
                    for seat in self.seats.values() {
                        if let Some((stream, since)) = seat.listener
                            && at > since
                        {
                            seat.mailbox.listen(packet.for_listener(stream), at);
                        }
                    }
                }
            }
            Event::Still(picture) => self.still(picture),
            Event::CaptureFailed => {
                self.stop_video();
                self.capturing = Feed::Off;
                self.capture_failed_at = Some(Instant::now());
            }
            Event::RefreshLayer => {
                if let Some((context, revision)) = self.engine.latest_layer(self.id) {
                    self.show_layer(context, revision);
                }
            }
            Event::NoLayer => self.take_video(),
            Event::RefreshTabs => {
                let tabs = self.engine.latest_tabs(self.id);
                let active = tabs
                    .iter()
                    .find(|tab| tab.selection.is_some())
                    .map(|tab| tab.id);
                return self.tabs(tabs, active);
            }
            Event::Tabs { tabs, active } => return self.tabs(tabs, active),
            Event::Shape(shape) => {
                self.state.shape = shape;
                self.publish();
            }
            Event::Menu {
                tab,
                frame,
                menu,
                items,
            } => self.open_list(tab, frame, menu, items),
            Event::Context { selection, link } => self.context_menu(&selection, link),
            Event::Copied(text) => self.copy(&text),
            Event::Icon { tab, png } => self.icon(tab, png),
            Event::Dialog { tab, mut dialog } => {
                dialog.message = cut(&dialog.message, MOST_MESSAGE);
                dialog.text = cut(&dialog.text, MOST_MESSAGE);
                self.dialogs.retain(|(other, _)| *other != tab);
                self.dialogs.push((tab, dialog));
                self.show_dialog();
            }
            Event::DialogClosed { tab } => {
                self.dialogs.retain(|(other, _)| *other != tab);
                self.show_dialog();
            }
            Event::Chooser {
                session,
                node,
                several,
            } => {
                self.open_chooser(session, node, several);
            }
            Event::PageFile { path, reply } => {
                let key = self
                    .chooser
                    .as_mut()
                    .and_then(|waiting| waiting.offer(path));
                drop(reply.send(key));
            }
            Event::DownloadBegan { guid, name } => self.download_began(guid, name),
            Event::DownloadEnded { guid, done } => self.download_ended(guid, done),
            Event::Delivered { guid, path } => self.delivered(&guid, path),
        }
        false
    }

    fn download_began(&mut self, guid: String, name: String) {
        if !std::mem::take(&mut self.may_download) || self.downloads.len() >= MOST_DOWNLOADS {
            self.engine
                .devtools()
                .send("Browser.cancelDownload", &json!({ "guid": guid }), None);
            return;
        }
        if self.state.downloads.len() == MOST_DOWNLOADS
            && let Some(index) = self.state.downloads.iter().position(|entry| entry.done)
        {
            self.remove_download(index);
        }
        self.downloads
            .insert(guid.clone(), self.state.downloads.len());
        self.state.downloads.push(Download {
            id: guid,
            name,
            path: String::new(),
            done: false,
        });
        self.dirty = true;
    }

    fn message(&mut self, viewer: &str, message: ToWindow) {
        let now = Instant::now();
        match message {
            ToWindow::Watch {
                size,
                decoders,
                anchors,
                opened,
                layer,
                chooser,
            } => {
                let Some(seat) = self.seats.get_mut(viewer) else {
                    return;
                };
                // Android pauses the video watch while its document picker is
                // on top. A new pipe must prove which request it is resuming.
                let resumed = if let Some(waiting) = &mut self.chooser
                    && chooser.as_ref() == Some(&waiting.chooser.id)
                    && seat.viewer.person == waiting.person
                    && seat.number != waiting.seat
                {
                    waiting.seat = seat.number;
                    true
                } else {
                    false
                };
                let local = seat.viewer.local;
                let watching = if layer && local && self.layer != Layer::Missing {
                    Watching::Layer
                } else {
                    Watching::Video
                };
                let start_video = watching == Watching::Video
                    && seat.viewing()
                        != Some(Viewing {
                            decoders: &decoders,
                            anchors,
                        });
                let start_layer = watching == Watching::Layer && !seat.hosts_layer();
                seat.watching = Some(watching);
                seat.decoders = decoders;
                seat.anchors = anchors;
                if start_video || start_layer {
                    seat.mailbox.pictures.retire();
                    seat.still_since = None;
                }
                if start_video {
                    self.flow.seat(viewer, anchors, local, now);
                } else if start_layer {
                    self.flow.leave(viewer);
                }
                if resumed {
                    self.interrupt_input();
                    self.control = Some(Control::of(viewer));
                    self.dirty = true;
                }
                self.used_at = now;
                if opened {
                    self.raise_pace(now);
                    self.opened(viewer);
                }
                self.control.get_or_insert_with(|| Control::of(viewer));
                self.keep_size(viewer, size);
                self.update_capture();
                if start_video {
                    self.start_video(now);
                } else if start_layer {
                    self.engine.command(ToEngine::Still { window: self.id });
                }
                self.welcome(viewer);
            }
            ToWindow::Listen { selection, stream } => {
                self.listen(viewer, selection, stream, now);
            }
            ToWindow::Detail { tile } => {
                if let Some(seat) = self.seats.get(viewer)
                    && seat
                        .mailbox
                        .pictures
                        .received(tile, self.flow.detail_rate(viewer, now), now)
                {
                    seat.mailbox.ready.notify_one();
                }
            }
            ToWindow::Ack { frame } => {
                if let Some(seat) = self.seats.get_mut(viewer).filter(|seat| seat.hosts_layer()) {
                    seat.still_since = None;
                } else {
                    self.flow.ack(viewer, frame, now);
                }
            }
            ToWindow::Rate { bitrate } => {
                let control = self.control.as_ref().map(|control| control.viewer.as_str());
                if self.flow.rate(viewer, bitrate, control, now).is_some() {
                    self.send_bitrate();
                }
            }
            ToWindow::Lost { frame } => {
                self.flow.lost(viewer, frame, now);
                self.ask_if_needed(now);
            }
            ToWindow::Keyframe if self.seats.get(viewer).is_some_and(Seat::hosts_layer) => {
                self.engine.command(ToEngine::Still { window: self.id });
            }
            ToWindow::Keyframe => {
                let seats = &self.seats;
                if let Some(ask) = self.flow.reset(viewer, now, |viewer| queued(seats, viewer)) {
                    self.ask(ask);
                }
            }
            ToWindow::Size { size } => self.keep_size(viewer, size),
            ToWindow::Input { input } => {
                self.raise_pace(now);
                self.input(viewer, input);
            }
        }
    }

    fn raise_pace(&mut self, now: Instant) {
        if let Some(pace) = self.pacer.acted(now) {
            self.engine.command(ToEngine::Encoder {
                window: self.id,
                command: EncoderCommand::Pace(pace),
            });
        }
    }

    fn stop_video(&mut self) {
        self.flow.stopped();
        for seat in self.seats.values_mut() {
            seat.mailbox.pictures.retire();
            seat.still_since = None;
        }
    }

    fn start_video(&mut self, now: Instant) {
        let seats = &self.seats;
        if self.capturing == Feed::Current
            && let Some(ask) = self.flow.start(now, |viewer, codec, message| {
                seats
                    .get(viewer)
                    .is_some_and(|seat| seat.send(codec, message))
            })
        {
            self.ask(ask);
        }
    }

    fn ask_if_needed(&mut self, now: Instant) {
        let seats = &self.seats;
        if self.capturing == Feed::Current
            && let Some(ask) = self
                .flow
                .ask_viewers(now, |viewer| seats.get(viewer).map(|s| &s.mailbox.pictures))
        {
            self.ask(ask);
        }
    }

    fn ask(&mut self, ask: Ask) {
        let Some(slot) = self.engine.command_slot() else {
            self.flow.unsent(ask);
            return;
        };
        slot.send(ToEngine::Encoder {
            window: self.id,
            command: self.flow.repair(ask),
        });
    }

    fn frame(&mut self, frame: EncodedFrame) {
        if self.capturing != Feed::Current {
            return;
        }
        let now = Instant::now();
        if !frame.picture.is_tile() {
            self.next_frame = self.next_frame.wrapping_add(1);
        }
        let seats = &self.seats;
        if let Some(ask) = self.flow.broadcast(
            self.next_frame,
            frame.picture,
            now,
            |viewer| queued(seats, viewer),
            |viewer, codec, message| {
                seats
                    .get(viewer)
                    .is_some_and(|seat| seat.send(codec, message))
            },
        ) {
            self.ask(ask);
        }
    }

    fn still(&mut self, picture: Encoded) {
        if self.layering != Feed::Current {
            return;
        }
        let now = Instant::now();
        let message = Frame {
            id: self.next_frame,
            codec: picture.codec,
            kind: FrameKind::Key,
            region: picture.region,
            detail: None,
            data: picture.data,
        }
        .encode();
        for seat in self
            .seats
            .values_mut()
            .filter(|seat| seat.hosts_layer() && seat.still_since.is_none())
        {
            if seat.mailbox.picture(message.clone()) {
                seat.still_since = Some(now);
            }
        }
    }

    fn retire_tab(&mut self) {
        self.sound = None;
        self.sent_sound = None;
        for seat in self.seats.values_mut() {
            seat.listener = None;
            seat.mailbox.silence();
        }
        self.interrupt_input();
        self.dirty |= !self.state.pointers.is_empty();
        self.state.pointers.clear();
        self.moved.clear();
        if self.active.is_some()
            && let Some(control) = &mut self.control
            && control.selection.is_none()
        {
            control.navigation = None;
        }
        self.stop_video();
        self.capturing.retire();
        self.layering.retire();
        self.dismiss_chooser();
    }

    fn tabs(&mut self, tabs: Vec<EngineTab>, active: Option<i64>) -> bool {
        if self.active == active && self.reported == tabs {
            self.send_navigation();
            if self.capturing == Feed::Retired || self.layering == Feed::Retired {
                self.update_capture();
            }
            return false;
        }
        let emptied = !self.state.tabs.is_empty() && tabs.is_empty();
        let before = self.reported.iter().find(|tab| Some(tab.id) == self.active);
        let after = tabs.iter().find(|tab| Some(tab.id) == active);
        let selection = after.and_then(|tab| tab.selection);
        let switched = self.active != active || self.state.selection != selection;
        let changed_address = before.map(|tab| &tab.address) != after.map(|tab| &tab.address);
        let foreground = switched
            || changed_address
            || before
                .zip(after)
                .is_some_and(|(old, new)| old.title != new.title || old.loading != new.loading);
        if switched {
            self.retire_tab();
        } else if changed_address {
            self.flow.invalidate_picture();
            self.dismiss_chooser();
        }
        self.active = active;
        self.state.selection = selection;
        self.state.tabs = tabs
            .iter()
            .map(|tab| Tab {
                id: tab.id.to_string(),
                title: cut(&tab.title, MOST_LINE),
                address: cut(&tab.address, MOST_ADDRESS),
                active: Some(tab.id) == self.active,
                loading: tab.loading,
                blocked: tab.blocked,
            })
            .collect();
        self.reported = tabs;
        self.sync_adblock();
        let open: HashSet<&str> = self.state.tabs.iter().map(|tab| tab.id.as_str()).collect();
        self.icons.retain(|tab, _| open.contains(tab.as_str()));
        self.new_icons.retain(|tab, _| open.contains(tab.as_str()));
        self.send_navigation();
        self.update_capture();
        if foreground {
            self.publish();
        } else {
            self.dirty = true;
        }
        emptied
    }

    fn sync_adblock(&mut self) -> bool {
        let address = self
            .active
            .and_then(|id| self.reported.iter().find(|tab| tab.id == id))
            .map(|tab| tab.address.as_str());
        let next = self.adblock.borrow_and_update().state_for(address);
        if self.state.adblock == next {
            false
        } else {
            self.state.adblock = next;
            true
        }
    }

    fn icon(&mut self, tab: i64, png: String) {
        let tab = tab.to_string();
        let png = if png.len() <= MOST_ICON {
            png
        } else {
            String::new()
        };
        if self
            .icons
            .get(&tab)
            .map_or(png.is_empty(), |icon| *icon == png)
        {
            return;
        }
        if png.is_empty() {
            self.icons.remove(&tab);
        } else {
            self.icons.insert(tab.clone(), png.clone());
        }
        self.new_icons.insert(tab, png);
        self.dirty = true;
    }

    fn send_bitrate(&mut self) {
        self.retry_bitrate = self.capturing == Feed::Current
            && !self.engine.try_command(ToEngine::Encoder {
                window: self.id,
                command: EncoderCommand::Bitrate(self.flow.bitrate()),
            });
    }

    fn listen(&mut self, viewer: &str, selection: u32, stream: Option<u32>, now: Instant) {
        if self.state.selection == Some(selection)
            && let Some(seat) = self.seats.get_mut(viewer)
            && seat.watching.is_some()
            && seat.listener.map(|(id, _)| id) != stream
        {
            seat.mailbox.silence();
            seat.listener = stream.map(|id| (id, now));
            self.update_sound();
        }
    }

    fn update_sound(&mut self) {
        let Some(selection) = self.state.selection else {
            return;
        };
        if self.seats.values().any(|seat| seat.listener.is_some()) {
            if self.sound.is_none() {
                self.next_sound = self.next_sound.wrapping_add(1);
                self.sound = Some(self.next_sound);
            }
        } else {
            self.sound = None;
        }
        if self.sound != self.sent_sound
            && self.configure(ToEngine::Listen {
                window: self.id,
                selection,
                stream: self.sound,
            })
        {
            self.sent_sound = self.sound;
        }
    }

    fn update_capture(&mut self) {
        self.update_sound();
        let format = stream::choose(
            self.engine.encodable(),
            self.seats.values().filter_map(Seat::viewing),
        );
        let window = self.id;
        let video = self.active.filter(|_| !self.flow.is_empty());
        if Feed::for_tab(video) != self.capturing {
            let command = match video {
                Some(tab) => ToEngine::Capture {
                    window,
                    tab,
                    settings: stream::Settings {
                        format,
                        bitrate: self.flow.bitrate(),
                        pace: self.pacer.pace(),
                    },
                },
                None => ToEngine::Stop { window },
            };
            if !self.configure(command) {
                return;
            }
            self.capturing = Feed::for_tab(video);
            self.retry_bitrate = false;
            self.format = format;
            if video.is_some() {
                self.flow.keyframe_asked(Instant::now());
            } else {
                self.stop_video();
            }
        } else if video.is_some() && format != self.format {
            if !self.configure(ToEngine::Encoder {
                window,
                command: EncoderCommand::Format(format),
            }) {
                return;
            }
            self.format = format;
            self.flow.keyframe_asked(Instant::now());
        }
        let layer = self
            .active
            .filter(|_| self.seats.values().any(Seat::hosts_layer));
        if Feed::for_tab(layer) != self.layering
            && self.configure(ToEngine::Layer { window, tab: layer })
        {
            self.layering = Feed::for_tab(layer);
            if layer.is_none() && !cfg!(target_os = "macos") && self.layer != Layer::Missing {
                self.layer = Layer::Coming;
            }
        }
    }

    fn configure(&mut self, command: ToEngine) -> bool {
        let sent = self.engine.try_command(command);
        self.retry_view |= !sent;
        sent
    }

    fn show_layer(&mut self, context: u32, revision: u32) {
        if self.layer == Layer::Missing
            || (!cfg!(target_os = "macos") && self.layering != Feed::Current)
        {
            return;
        }
        if !cfg!(target_os = "macos") && revision <= self.layer_revision {
            if revision == self.layer_revision && self.layer == Layer::Shows(context) {
                for seat in self.seats.values().filter(|seat| seat.hosts_layer()) {
                    if seat.mailbox.pictures.queued() == 0 {
                        seat.mailbox
                            .picture(Bytes::from_static(b"\0{\"paint\":true}"));
                    }
                }
            }
            return;
        }
        self.layer_revision = revision;
        self.layer = Layer::Shows(context);
        self.publish();
    }

    fn take_video(&mut self) {
        let now = Instant::now();
        self.layer = Layer::Missing;
        let mut moved = false;
        for (viewer, seat) in &mut self.seats {
            if seat.hosts_layer() {
                seat.watching = Some(Watching::Video);
                seat.mailbox.pictures.retire();
                seat.still_since = None;
                self.flow.seat(viewer, seat.anchors, seat.viewer.local, now);
                moved = true;
            }
        }
        self.update_capture();
        if moved {
            self.start_video(now);
            self.publish();
        }
    }

    fn keep_size(&mut self, viewer: &str, size: Size) {
        if let Some(seat) = self.seats.get_mut(viewer) {
            seat.size = Some(size);
        }
        self.follow();
    }

    fn driven(&mut self, acting: bool) {
        self.used_at = Instant::now();
        if !acting {
            return;
        }
        self.interrupt_input();
        self.cancel_navigation();
        self.dismiss_chooser();
        self.may_download = true;
        self.actor = Actor::Agent;
    }

    fn acted(&mut self, viewer: &str) {
        self.actor = Actor::Person;
        if let Some(waiting) = &self.chooser
            && self
                .seats
                .get(viewer)
                .is_none_or(|seat| seat.number != waiting.seat)
        {
            self.dismiss_chooser();
        }
        if !self.in_control(viewer) {
            self.interrupt_input();
            self.control = Some(Control::of(viewer));
        }
    }

    fn opened(&mut self, viewer: &str) {
        let person = |view: &str| self.seats.get(view).map(|seat| &seat.viewer.person);
        let own = self.control.as_ref().is_some_and(|control| {
            self.device.idle()
                && control.viewer != viewer
                && person(viewer).is_some()
                && person(&control.viewer) == person(viewer)
        });
        if own {
            self.dismiss_chooser();
            self.control = Some(Control::of(viewer));
        }
    }

    fn in_control(&self, viewer: &str) -> bool {
        self.control
            .as_ref()
            .is_some_and(|control| control.viewer == viewer)
    }

    fn gone(&mut self, left: &Seat) {
        self.forget_pointer(&left.viewer.id);
        if self.in_control(&left.viewer.id) {
            self.interrupt_input();
            self.control = self
                .seats
                .values()
                .min_by_key(|seat| (seat.viewer.person != left.viewer.person, seat.number))
                .map(|seat| Control::of(&seat.viewer.id));
        }
        self.follow();
    }

    fn follow(&mut self) {
        if self.answering {
            return;
        }
        let Some(size) = self
            .control
            .as_ref()
            .filter(|_| !self.device.dragging())
            .and_then(|control| self.seats.get(&control.viewer))
            .and_then(|seat| seat.size)
            .and_then(|size| fitted(size, self.seats.values().filter_map(|seat| seat.size)))
        else {
            return;
        };
        if size == self.size {
            return;
        }
        if let Some(answer) = self.answer.take() {
            self.answering = true;
            let events = self.events.clone();
            tokio::spawn(async move {
                drop(tokio::time::timeout(ANSWER_LIMIT, answer.wait()).await);
                if let Some(events) = events.upgrade() {
                    drop(events.send(Event::Answered).await);
                }
            });
            return;
        }
        self.resize(size);
    }

    fn resize(&mut self, size: Size) {
        if self.configure(ToEngine::Resize {
            window: self.id,
            size,
        }) {
            self.flow.invalidate_picture();
            self.size = size;
            self.state.width = size.width;
            self.state.height = size.height;
            self.publish();
        }
    }

    fn select(&mut self, selection: Selection) {
        self.interrupt_input();
        self.dismiss_chooser();
        if let Some(control) = &mut self.control {
            control.navigation = None;
            control.selection = Some(selection);
            control.deadline = tokio::time::Instant::now() + ATTACH_LIMIT;
            self.send_navigation();
        }
    }

    fn active_session(&self) -> Option<String> {
        let tab = self.active?;
        let target = self
            .reported
            .iter()
            .find(|known| known.id == tab)?
            .target
            .as_ref()?;
        self.engine.session_of(target)
    }

    fn interrupt_input(&mut self) {
        if let Some(answer) = self.device.interrupt(self.engine.devtools()) {
            self.answer = Some(answer);
        }
    }

    fn navigate(&mut self, navigation: Navigation) {
        self.interrupt_input();
        let Some(control) = &mut self.control else {
            return;
        };
        if control.navigation.is_none() || matches!(navigation, Navigation::Open(_)) {
            control.navigation = Some(navigation);
            if control.selection.is_none() {
                control.deadline = tokio::time::Instant::now() + ATTACH_LIMIT;
            }
        }
        self.send_navigation();
    }

    fn cancel_navigation(&mut self) {
        if let Some(control) = &mut self.control {
            control.selection = None;
            control.navigation = None;
        }
    }

    fn send_navigation(&mut self) {
        let Some(control) = &mut self.control else {
            return;
        };
        if control.selection.is_none() && control.navigation.is_none() {
            return;
        }
        if tokio::time::Instant::now() >= control.deadline {
            self.cancel_navigation();
            return;
        }
        match &mut control.selection {
            Some(Selection::Tab { id, sent }) => {
                if !self.reported.iter().any(|known| known.id == *id) {
                    self.cancel_navigation();
                    return;
                }
                if !*sent {
                    *sent = self.engine.try_command(ToEngine::Activate { tab: *id });
                }
                if !*sent || self.active != Some(*id) {
                    return;
                }
            }
            Some(Selection::New(opening)) => {
                let Some(request) = opening else {
                    *opening = self.engine.open_tab(self.id, BLANK);
                    return;
                };
                let Some(tab) = request.tab(&self.reported) else {
                    return;
                };
                if self.active != Some(tab) {
                    self.cancel_navigation();
                    return;
                }
            }
            None => {}
        }
        control.selection = None;
        let Some(navigation) = &control.navigation else {
            return;
        };
        let (method, params) = match navigation {
            Navigation::Open(address) => ("Page.navigate", json!({ "url": address })),
            Navigation::Reload => ("Page.reload", json!({})),
        };
        let Some(session) = self.active_session() else {
            return;
        };
        if self
            .engine
            .devtools()
            .try_send(method, &params, Some(&session))
        {
            self.may_download = true;
            self.cancel_navigation();
        }
    }

    fn input(&mut self, viewer: &str, event: Input) {
        let switching = self
            .control
            .as_ref()
            .is_some_and(|control| control.selection.is_some());
        let (acts, activity) = match &event {
            Input::Device(input) => {
                if let viewer::Input::Mouse { x, y, .. } = input {
                    self.point(viewer, *x, *y);
                }
                let acts = input.takes_control();
                if switching
                    || (!acts && !self.in_control(viewer) && !(self.device.idle() && input.hover()))
                {
                    return;
                }
                let hover = matches!(
                    input,
                    viewer::Input::Mouse {
                        action: MouseAction::Move,
                        button: MouseButton::None,
                        ..
                    }
                );
                (acts, !hover)
            }
            Input::Browser(Act::Back | Act::Forward) if switching => return,
            Input::Browser(Act::Files { .. } | Act::CancelInput) => (false, false),
            Input::Browser(_) => (true, true),
        };
        if activity {
            self.used_at = Instant::now();
            self.used.send_replace(Some(self.used_at));
        }
        if acts {
            self.acted(viewer);
        }
        match event {
            Input::Device(input) => {
                let moving = matches!(
                    input,
                    viewer::Input::Mouse {
                        action: MouseAction::Move,
                        ..
                    }
                );
                let starts = matches!(
                    input,
                    viewer::Input::Mouse {
                        action: MouseAction::Press,
                        ..
                    } | viewer::Input::Key {
                        action: viewer::KeyAction::Down,
                        ..
                    } | viewer::Input::Text { .. }
                );
                if let Some(session) = self.active_session()
                    && let Ok(answer) = self.device.send(self.engine.devtools(), session, input)
                {
                    self.may_download |= starts;
                    if answer.is_some() {
                        self.answer = answer;
                    }
                }
                if moving {
                    return;
                }
            }
            Input::Browser(act) => self.act(viewer, act),
        }
        self.follow();
    }

    fn known_tab(&self, id: &str) -> Option<i64> {
        let tab = id.parse().ok()?;
        self.reported
            .iter()
            .any(|seen| seen.id == tab)
            .then_some(tab)
    }

    fn act(&mut self, viewer: &str, act: Act) {
        match act {
            Act::CancelInput => {
                if self.in_control(viewer) {
                    self.interrupt_input();
                }
            }
            Act::Open { address } => self.navigate(Navigation::Open(input::address(&address))),
            Act::Back | Act::Forward => {
                self.interrupt_input();
                self.move_in_history(if matches!(act, Act::Back) { -1 } else { 1 });
            }
            Act::Reload => self.navigate(Navigation::Reload),
            Act::Tab { id } => {
                if let Some(tab) = self.known_tab(&id) {
                    self.select(Selection::Tab {
                        id: tab,
                        sent: false,
                    });
                }
            }
            Act::NewTab => self.select(Selection::New(None)),
            Act::CloseTab { id } => {
                if let Some(tab) = self.known_tab(&id) {
                    if self.active == Some(tab) {
                        self.interrupt_input();
                    }
                    self.engine.command(ToEngine::CloseTab { tab });
                }
            }
            Act::Choose { menu, choice } => self.choose(viewer, menu, choice),
            Act::Dialog { accept, text } => self.answer_dialog(accept, text),
            Act::Files { chooser, paths } => self.give_files(viewer, &chooser, &paths),
            Act::Adblock { enabled, site } => self.set_adblock(site, enabled),
        }
    }

    fn set_adblock(&mut self, site: bool, enabled: bool) {
        let active_tab = self
            .active
            .and_then(|id| self.reported.iter().find(|tab| tab.id == id));
        let host = if site {
            let Some(host) = active_tab.and_then(|tab| crate::adblock::page_host(&tab.address))
            else {
                return;
            };
            Some(host)
        } else {
            None
        };
        let Some(config) = self.adblock_control.change(host.as_deref(), enabled) else {
            return;
        };
        self.engine.command(ToEngine::Adblock {
            enabled: config.enabled,
            excluded: config.excluded,
        });
        if let Some(tab) = active_tab.filter(|tab| !tab.address.is_empty() && tab.address != BLANK)
        {
            self.engine.command(ToEngine::Reload { tab: tab.id });
        }
        if self.sync_adblock() {
            self.publish();
        }
    }

    fn move_in_history(&mut self, step: i64) {
        let Some(session) = self.active_session() else {
            return;
        };
        self.may_download = true;
        let devtools = self.engine.devtools().clone();
        tokio::spawn(async move {
            let Ok(history) = devtools
                .call("Page.getNavigationHistory", json!({}), Some(&session))
                .await
            else {
                return;
            };
            let entry = history["currentIndex"]
                .as_i64()
                .and_then(|index| usize::try_from(index + step).ok())
                .and_then(|index| history["entries"].get(index))
                .and_then(|entry| entry["id"].as_i64());
            if let Some(entry) = entry {
                devtools.send(
                    "Page.navigateToHistoryEntry",
                    &json!({ "entryId": entry }),
                    Some(&session),
                );
            }
        });
    }

    fn open_list(&mut self, tab: i64, frame: i64, menu: u32, items: Vec<MenuItem>) {
        let Some(viewer) = self.control.as_ref().map(|control| control.viewer.clone()) else {
            return;
        };
        self.open_menu = Some(OpenMenu { tab, frame, menu });
        let items = items
            .into_iter()
            .take(MOST_ITEMS)
            .map(|item| MenuItem {
                label: cut(&item.label, MOST_LINE),
                ..item
            })
            .collect();
        self.state.menu = Some(self.menu_of(viewer, menu, items, None));
        self.dirty = true;
    }

    fn context_menu(&mut self, selection: &str, link: Option<String>) {
        let Some(viewer) = self.control.as_ref().map(|control| control.viewer.clone()) else {
            return;
        };
        let context = MenuContext {
            selection: cut(selection, MOST_LINE),
            link: link.as_deref().map(|link| cut(link, MOST_ADDRESS)),
        };
        self.open_menu = None;
        self.context = Some(Context {
            selection: cut(selection, MOST_TEXT),
            link,
        });
        self.state.menu = Some(self.menu_of(viewer, CONTEXT_MENU, Vec::new(), Some(context)));
        self.dirty = true;
    }

    fn menu_of(
        &self,
        viewer: String,
        id: u32,
        items: Vec<MenuItem>,
        context: Option<MenuContext>,
    ) -> Menu {
        let (x, y) = self
            .state
            .pointers
            .iter()
            .find(|p| p.viewer == viewer)
            .map(|p| (p.x, p.y))
            .unwrap_or_else(|| {
                (
                    f64::from(self.state.width) / 2.0,
                    f64::from(self.state.height) / 2.0,
                )
            });
        Menu {
            id,
            viewer,
            x,
            y,
            items,
            context,
        }
    }

    fn copy(&mut self, text: &str) {
        if self.actor == Actor::Agent {
            return;
        }
        if let Some(viewer) = self.control.as_ref().map(|control| control.viewer.clone()) {
            self.copied = Some(Copied {
                viewer,
                text: cut(text, MOST_TEXT),
            });
            self.dirty = true;
        }
    }

    fn choose(&mut self, viewer: &str, menu: u32, choice: Option<u32>) {
        if self
            .state
            .menu
            .take_if(|open| open.id == menu && open.viewer == viewer)
            .is_none()
        {
            return;
        }
        self.dirty = true;
        if menu == CONTEXT_MENU {
            let copy = self.context.take().and_then(|context| match choice {
                Some(COPY_SELECTION) => Some(context.selection).filter(|words| !words.is_empty()),
                Some(COPY_LINK) => context.link,
                _ => None,
            });
            if let Some(text) = copy {
                self.copied = Some(Copied {
                    viewer: viewer.to_owned(),
                    text,
                });
            }
            return;
        }
        if let Some(open) = self.open_menu.take().filter(|open| open.menu == menu) {
            self.may_download |= choice.is_some();
            self.engine.command(ToEngine::Pick {
                tab: open.tab,
                frame: open.frame,
                menu,
                choice,
            });
        }
    }

    fn answer_dialog(&mut self, accept: bool, text: Option<String>) {
        if let Some((tab, _)) = self.dialogs.pop() {
            self.may_download |= accept;
            self.engine.command(ToEngine::Dialog { tab, accept, text });
        }
        self.show_dialog();
    }

    fn show_dialog(&mut self) {
        let shown = self.dialogs.last().map(|(_, dialog)| dialog.clone());
        if shown != self.state.dialog {
            self.state.dialog = shown;
            self.dirty = true;
        }
    }

    fn dismiss_chooser(&mut self) {
        if self.chooser.take().is_some() {
            self.dirty = true;
        }
    }

    fn open_chooser(&mut self, session: String, node: i64, several: bool) {
        if self.actor == Actor::Agent || self.active_session().as_ref() != Some(&session) {
            return;
        }
        self.dismiss_chooser();
        let Some(control) = &self.control else { return };
        let Some(seat) = self.seats.get(&control.viewer) else {
            return;
        };
        let Some(id) = file_key() else { return };
        self.chooser = Some(Waiting {
            seat: seat.number,
            person: seat.viewer.person.clone(),
            chooser: Chooser { id, several },
            session,
            node,
            files: HashMap::new(),
        });
        self.dirty = true;
    }

    fn give_files(&mut self, viewer: &str, chooser: &str, keys: &[String]) {
        let Some(waiting) = &self.chooser else { return };
        let Some(seat) = self.seats.get(viewer) else {
            return;
        };
        if !self.in_control(viewer) || waiting.seat != seat.number || chooser != waiting.chooser.id
        {
            return;
        }
        if self.active_session().as_ref() != Some(&waiting.session) {
            self.dismiss_chooser();
            return;
        }
        let Some(files) = waiting.selected(keys) else {
            return;
        };
        if !files.is_empty() {
            self.engine.devtools().send(
                "DOM.setFileInputFiles",
                &json!({ "files": files, "backendNodeId": waiting.node }),
                Some(&waiting.session),
            );
        }
        self.chooser = None;
        self.dirty = true;
    }

    fn download_ended(&mut self, guid: String, done: bool) {
        let source = self.engine.download_path(&guid);
        let Some(&index) = self.downloads.get(&guid).filter(|_| done) else {
            self.delivered(&guid, None);
            tokio::spawn(async move { drop(tokio::fs::remove_file(source).await) });
            return;
        };
        let name = self.state.downloads[index].name.clone();
        let folder = self.folder.clone();
        let events = self.events.clone();
        tokio::spawn(async move {
            let path = match deliver(&source, &folder, &name).await {
                Ok(path) => Some(path),
                Err(problem) => {
                    tracing::warn!(%problem, "the download stays out of the folder");
                    drop(tokio::fs::remove_file(source).await);
                    None
                }
            };
            if let Some(events) = events.upgrade() {
                drop(events.send(Event::Delivered { guid, path }).await);
            }
        });
    }

    fn delivered(&mut self, guid: &str, path: Option<PathBuf>) {
        let Some(index) = self.downloads.remove(guid) else {
            return;
        };
        if let Some(path) = path {
            let entry = &mut self.state.downloads[index];
            entry.path = path.display().to_string();
            entry.done = true;
        } else {
            self.remove_download(index);
        }
        self.dirty = true;
    }

    fn remove_download(&mut self, index: usize) {
        self.state.downloads.remove(index);
        for position in self.downloads.values_mut() {
            if *position > index {
                *position -= 1;
            }
        }
    }
}

fn fitted(size: Size, views: impl IntoIterator<Item = Size>) -> Option<Size> {
    if !usable(size) {
        return None;
    }
    let width = size.width.max(NARROWEST);
    let height = (u64::from(size.height) * u64::from(width) + u64::from(size.width) / 2)
        / u64::from(size.width);
    let height = u32::try_from(height).map_or(*SIZES.end(), |height| height.min(*SIZES.end()));
    let scale = size.scale * f32::from(u16::try_from(size.width).ok()?)
        / f32::from(u16::try_from(width).ok()?);
    let scale = views
        .into_iter()
        .filter_map(|view| shown(view, width, height))
        .fold(scale.clamp(1.0, 4.0), f32::max)
        .min(4.0);
    encodable(
        Size {
            width,
            height,
            scale,
        },
        MOST_PICTURE,
    )
}

fn usable(size: Size) -> bool {
    SIZES.contains(&size.width) && SIZES.contains(&size.height) && size.scale > 0.0
}

fn shown(view: Size, width: u32, height: u32) -> Option<f32> {
    if !usable(view) {
        return None;
    }
    let side = |points: u32| u16::try_from(points).ok().map(f32::from);
    let fit = f32::min(
        side(view.width)? / side(width)?,
        side(view.height)? / side(height)?,
    );
    Some(fit * view.scale)
}

fn encodable(size: Size, (most_long, most_short): (u16, u16)) -> Option<Size> {
    let tall = size.height > size.width;
    let (long, short) = if tall {
        (size.height, size.width)
    } else {
        (size.width, size.height)
    };
    let (longest, shortest) = (u32::from(most_long), u32::from(most_short));
    if long > longest || short > shortest {
        let (long, short) = if long * shortest >= short * longest {
            (longest, short * longest / long)
        } else {
            (long * shortest / short, shortest)
        };
        let (width, height) = if tall { (short, long) } else { (long, short) };
        return Some(Size {
            width: width.max(NARROWEST),
            height,
            scale: 1.0,
        });
    }
    let (long, short) = (
        f32::from(u16::try_from(long).ok()?),
        f32::from(u16::try_from(short).ok()?),
    );
    let (longest, shortest) = (f32::from(most_long), f32::from(most_short));
    let fits = |scale: f32| (long * scale).ceil() <= longest && (short * scale).ceil() <= shortest;
    let mut scale = size.scale.min(longest / long).min(shortest / short);
    while !fits(scale) {
        scale = scale.next_down();
    }
    Some(Size { scale, ..size })
}

fn cut(text: &str, most: usize) -> String {
    text[..text.floor_char_boundary(most)].to_owned()
}

async fn deliver(source: &Path, folder: &Path, name: &str) -> Result<PathBuf, Error> {
    use tokio::io::AsyncWriteExt as _;

    let name = Path::new(name)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("download");
    tokio::fs::create_dir_all(folder).await?;
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name);
    let extension = path.extension().and_then(|extension| extension.to_str());
    for number in 1u32.. {
        let target = if number == 1 {
            folder.join(name)
        } else {
            folder.join(extension.map_or_else(
                || format!("{stem} {number}"),
                |extension| format!("{stem} {number}.{extension}"),
            ))
        };
        // Reserve the name atomically, even when another window finishes at the same time.
        match tokio::fs::hard_link(source, &target).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                let mut input = tokio::fs::File::open(source).await?;
                let mut output = match tokio::fs::File::create_new(&target).await {
                    Ok(file) => file,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error.into()),
                };
                let copied = async {
                    tokio::io::copy(&mut input, &mut output).await?;
                    output.flush().await
                }
                .await;
                if let Err(error) = copied {
                    drop(output);
                    drop(tokio::fs::remove_file(&target).await);
                    return Err(error.into());
                }
            }
        }
        drop(tokio::fs::remove_file(source).await);
        return Ok(target);
    }
    Err(Error::Io(std::io::ErrorKind::AlreadyExists.into()))
}

#[cfg(test)]
mod tests {
    use stream::Codec;

    use super::*;

    fn live() -> Live {
        let adblock = Arc::new(AdblockControl::new(crate::Privacy::default(), None));
        let watch = adblock.watch();
        Live::new(
            Engine::idle(),
            1,
            PathBuf::new(),
            watch::channel(State::default()).0,
            watch::channel(None).0,
            mpsc::channel(1).0.downgrade(),
            adblock,
            watch,
        )
    }

    async fn join(live: &mut Live, id: &str) -> Pipe {
        join_of(live, id, id).await
    }

    async fn join_of(live: &mut Live, id: &str, person: &str) -> Pipe {
        join_from(live, id, person, false).await
    }

    async fn watching(live: &mut Live, id: &str) -> Pipe {
        watching_of(live, id, id).await
    }

    async fn watching_of(live: &mut Live, id: &str, person: &str) -> Pipe {
        let pipe = join_of(live, id, person).await;
        rejoin(live, id, view(800, 600)).await;
        pipe
    }

    async fn join_from(live: &mut Live, id: &str, person: &str, local: bool) -> Pipe {
        let (open, closed) = oneshot::channel();
        let mailbox = Arc::new(Mailbox::default());
        let viewer = Viewer {
            id: id.to_owned(),
            person: person.to_owned(),
            name: person.to_owned(),
            local,
        };
        let seat = SEATS.fetch_add(1, Ordering::Relaxed);
        live.handle(Event::Join {
            viewer,
            seat,
            open,
            mailbox: Arc::clone(&mailbox),
        })
        .await;
        Pipe {
            viewer: id.to_owned(),
            seat,
            closed,
            mailbox,
            events: mpsc::channel(1).0,
        }
    }

    fn newest(pipe: &Pipe) -> Option<State> {
        match pipe.mailbox.take()? {
            ToViewer::State(state) => Some(*state),
            ToViewer::Motion { .. } => panic!("expected a window snapshot"),
        }
    }

    fn copied(pipe: &Pipe) -> Option<String> {
        newest(pipe).and_then(|state| state.copied)
    }

    async fn say(live: &mut Live, viewer: &str, input: serde_json::Value) {
        let message = serde_json::from_value(json!({ "type": "input", "input": input })).unwrap();
        live.handle(Event::Message {
            seat: live.seats[viewer].number,
            viewer: viewer.to_owned(),
            message,
        })
        .await;
    }

    async fn press(live: &mut Live, viewer: &str) {
        let press = json!({ "kind": "mouse", "action": "press", "x": 1, "y": 1, "button": "left", "clicks": 1 });
        say(live, viewer, press).await;
    }

    fn view(width: u32, height: u32) -> Size {
        Size {
            width,
            height,
            scale: 2.0,
        }
    }

    async fn look(live: &mut Live, viewer: &str, size: Size) {
        watch(live, viewer, size, true).await;
    }

    async fn rejoin(live: &mut Live, viewer: &str, size: Size) {
        watch(live, viewer, size, false).await;
    }

    async fn watch(live: &mut Live, viewer: &str, size: Size, opened: bool) {
        watch_hosting(live, viewer, size, opened, false).await;
    }

    async fn watch_hosting(live: &mut Live, viewer: &str, size: Size, opened: bool, layer: bool) {
        live.handle(Event::Message {
            seat: live.seats[viewer].number,
            viewer: viewer.to_owned(),
            message: ToWindow::Watch {
                size,
                decoders: vec![H264],
                anchors: false,
                opened,
                layer,
                chooser: None,
            },
        })
        .await;
    }

    const H264: Decoder = Decoder {
        codec: Codec::H264,
        hardware: true,
        detail: false,
    };

    async fn reshape(live: &mut Live, viewer: &str, size: Size) {
        live.handle(Event::Message {
            seat: live.seats[viewer].number,
            viewer: viewer.to_owned(),
            message: ToWindow::Size { size },
        })
        .await;
    }

    async fn open_chooser(live: &mut Live, node: i64, several: bool) {
        live.engine
            .attached(&json!({"sessionId":"page","targetInfo":{"targetId":"tab"}}));
        live.tabs(
            vec![EngineTab {
                id: 1,
                window: 1,
                target: Some("tab".to_owned()),
                title: String::new(),
                address: "about:blank".to_owned(),
                selection: Some(1),
                loading: false,
                blocked: 0,
            }],
            Some(1),
        );
        live.handle(Event::Chooser {
            session: "page".to_owned(),
            node,
            several,
        })
        .await;
        live.publish();
    }

    #[tokio::test]
    async fn file_chooser_rejects_a_late_cancellation_or_a_different_viewer() {
        let mut live = live();
        let ana = watching(&mut live, "ana").await;
        let bob = watching(&mut live, "bob").await;
        open_chooser(&mut live, 1, true).await;
        let first = serde_json::to_value(newest(&ana).unwrap().chooser.unwrap()).unwrap();
        assert!(newest(&bob).unwrap().chooser.is_none());
        open_chooser(&mut live, 2, true).await;
        let second = serde_json::to_value(newest(&ana).unwrap().chooser.unwrap()).unwrap();
        let cancel = |id: &serde_json::Value| json!({"kind": "files", "chooser": id, "paths": []});
        say(&mut live, "ana", cancel(&first["id"])).await;
        assert!(live.chooser.is_some());
        assert_ne!(first["id"], second["id"]);
        say(&mut live, "bob", cancel(&second["id"])).await;
        assert!(live.chooser.is_some());
        assert!(live.in_control("ana"));
        say(&mut live, "ana", cancel(&second["id"])).await;
        assert!(live.chooser.is_none());
    }

    #[tokio::test]
    async fn file_chooser_does_not_follow_control_or_a_reconnected_viewer() {
        let mut live = live();
        let _ana = watching(&mut live, "ana").await;
        let bob = watching(&mut live, "bob").await;
        open_chooser(&mut live, 1, true).await;
        press(&mut live, "bob").await;
        live.publish();
        assert!(newest(&bob).unwrap().chooser.is_none());
        open_chooser(&mut live, 2, true).await;
        let other = watching(&mut live, "bob").await;
        assert!(newest(&other).unwrap().chooser.is_none());
    }

    async fn offer(live: &mut Live, path: &Path) -> Option<String> {
        let (reply, answer) = oneshot::channel();
        live.handle(Event::PageFile {
            path: path.to_owned(),
            reply,
        })
        .await;
        answer.await.unwrap()
    }

    #[tokio::test]
    async fn file_chooser_resolves_only_the_current_staged_selection_in_order() {
        let folder = tempfile::tempdir().unwrap();
        let a = folder.path().join("a.txt");
        let b = folder.path().join("b.txt");
        tokio::fs::write(&a, "first").await.unwrap();
        tokio::fs::write(&b, "second").await.unwrap();
        let mut live = live();
        let _ana = watching(&mut live, "ana").await;
        assert!(offer(&mut live, &a).await.is_none());
        open_chooser(&mut live, 1, true).await;
        let key_a = offer(&mut live, &a).await.unwrap();
        let key_b = offer(&mut live, &b).await.unwrap();
        let waiting = live.chooser.as_ref().unwrap();
        assert_ne!(key_a, key_b);
        assert!(!key_a.contains("a.txt"));
        let keys = [key_b.clone(), key_a.clone()];
        assert_eq!(waiting.selected(&keys).unwrap(), [b.as_path(), a.as_path()]);
        assert!(waiting.selected(&[key_a.clone(), key_a.clone()]).is_none());
        assert!(waiting.selected(&[a.display().to_string()]).is_none());
        let id = waiting.chooser.id.clone();
        say(
            &mut live,
            "ana",
            json!({"kind":"files", "chooser":id, "paths":keys}),
        )
        .await;
        assert!(live.chooser.is_none());

        open_chooser(&mut live, 2, false).await;
        let id = live.chooser.as_ref().unwrap().chooser.id.clone();
        let old = offer(&mut live, &a).await.unwrap();
        let second = offer(&mut live, &b).await.unwrap();
        say(
            &mut live,
            "ana",
            json!({"kind":"files", "chooser":id, "paths":[old, second]}),
        )
        .await;
        assert!(live.chooser.is_some());
        open_chooser(&mut live, 3, true).await;
        let id = live.chooser.as_ref().unwrap().chooser.id.clone();
        assert!(
            serde_json::from_value::<ToWindow>(
                json!({"type":"input", "input":{"kind":"files","paths":[]}})
            )
            .is_err()
        );
        say(
            &mut live,
            "ana",
            json!({"kind":"files","chooser":id,"paths":[old]}),
        )
        .await;
        assert!(live.chooser.is_some());
        let current = offer(&mut live, &b).await.unwrap();
        say(
            &mut live,
            "ana",
            json!({"kind":"files","chooser":id,"paths":[current]}),
        )
        .await;
        assert!(live.chooser.is_none());
    }

    #[tokio::test]
    async fn file_chooser_expires_on_navigation_or_an_agent_taking_over() {
        let mut live = live();
        let _ana = watching(&mut live, "ana").await;
        open_chooser(&mut live, 1, true).await;
        let mut next = live.reported.clone();
        next[0].address = "about:blank#new".to_owned();
        live.tabs(next, Some(1));
        assert!(live.chooser.is_none());
        open_chooser(&mut live, 2, true).await;
        live.driven(false);
        assert!(live.chooser.is_some());
        live.driven(true);
        assert!(live.chooser.is_none());
        open_chooser(&mut live, 3, true).await;
        assert!(live.chooser.is_none());
    }

    #[tokio::test]
    async fn file_chooser_can_resume_after_the_system_picker_pauses_a_phone() {
        let mut live = live();
        let phone = watching_of(&mut live, "old", "ana").await;
        let other = watching(&mut live, "bob").await;
        open_chooser(&mut live, 1, true).await;
        let id = newest(&phone).unwrap().chooser.unwrap().id;
        live.handle(Event::Leave {
            viewer: phone.viewer.clone(),
            seat: phone.seat,
        })
        .await;
        let resume = || ToWindow::Watch {
            size: view(800, 600),
            decoders: vec![H264],
            anchors: false,
            opened: false,
            layer: false,
            chooser: Some(id.clone()),
        };
        live.message("bob", resume());
        assert!(newest(&other).unwrap().chooser.is_none());
        let back = watching_of(&mut live, "new", "ana").await;
        assert!(newest(&back).unwrap().chooser.is_none());
        live.message("new", resume());
        assert_eq!(newest(&back).unwrap().chooser.unwrap().id, id);
        let key = offer(&mut live, Path::new("one")).await.unwrap();
        say(
            &mut live,
            "new",
            json!({"kind":"files","chooser":id,"paths":[key]}),
        )
        .await;
        assert!(live.chooser.is_none());
    }

    #[tokio::test]
    async fn an_old_pipe_cannot_resize_the_new_view_of_the_same_browser() {
        let mut live = live();
        let old = watching(&mut live, "phone").await;
        let current = watching(&mut live, "phone").await;
        let size = live.seats["phone"].size;
        live.handle(Event::Message {
            viewer: "phone".to_owned(),
            seat: old.seat,
            message: ToWindow::Size {
                size: view(1024, 768),
            },
        })
        .await;
        assert_eq!(live.seats["phone"].number, current.seat);
        assert_eq!(live.seats["phone"].size, size);
    }

    #[tokio::test]
    async fn a_copy_stays_with_the_viewer_who_asked_and_not_after_an_agent_command() {
        let mut live = live();
        let ana = watching(&mut live, "ana").await;
        let bob = watching(&mut live, "bob").await;
        press(&mut live, "ana").await;
        press(&mut live, "bob").await;
        let copy = json!({ "kind": "key", "action": "down", "key": "c", "code": "KeyC", "keyCode": 67, "modifiers": 4 });
        say(&mut live, "ana", copy).await;
        live.handle(Event::Copied("word".to_owned())).await;
        live.publish();
        assert_eq!(copied(&ana).as_deref(), Some("word"));
        assert_eq!(copied(&bob), None);

        live.driven(true);
        live.handle(Event::Copied("agent-secret".to_owned())).await;
        live.publish();
        assert_eq!(copied(&ana), None);
        assert_eq!(copied(&bob), None);
    }

    #[tokio::test]
    async fn the_newest_state_reaches_a_viewer_whose_queue_is_full_of_pictures() {
        let mut live = live();
        let mut ana = join(&mut live, "ana").await;
        look(&mut live, "ana", view(900, 700)).await;
        while ana.mailbox.picture(Bytes::from_static(&[1])) {}
        reshape(&mut live, "ana", view(1100, 700)).await;
        let state = ana.receive().await.unwrap();
        assert_eq!(state[0], 0, "the state must come before the pictures");
        let state: serde_json::Value = serde_json::from_slice(&state[1..]).unwrap();
        assert_eq!(
            (&state["width"], &state["height"]),
            (&json!(1100), &json!(700))
        );
    }

    const KEY: u8 = 1;

    fn open_tab(id: i64) -> Event {
        Event::Tabs {
            tabs: vec![EngineTab {
                id,
                window: 1,
                target: None,
                title: String::new(),
                address: String::new(),
                selection: Some(1),
                loading: false,
                blocked: 0,
            }],
            active: Some(id),
        }
    }

    #[test]
    fn busy_sound_motion_and_pictures_share_the_mailbox_after_a_tab_update() {
        let mailbox = Mailbox::default();
        let pointer = Pointer {
            viewer: "viewer".into(),
            person: "person".into(),
            name: "name".into(),
            x: 0.,
            y: 0.,
        };
        let frame = Bytes::from_static(b"picture");
        let sound = Bytes::from_static(b"sound");
        mailbox.listen(sound.clone(), Instant::now());
        mailbox.put(State::default());
        assert_eq!(mailbox.next().unwrap()[0], viewer::JSON);
        for _ in 0..8 {
            assert!(mailbox.picture(frame.clone()));
            mailbox.motion(&pointer);
            mailbox.listen(sound.clone(), Instant::now());
            assert_eq!(mailbox.next().unwrap(), sound);
            assert_eq!(mailbox.next().unwrap()[0], viewer::JSON);
            mailbox.motion(&pointer);
            mailbox.listen(sound.clone(), Instant::now());
            assert_eq!(mailbox.next().unwrap(), sound);
            assert_eq!(mailbox.next().unwrap(), frame);
        }
    }

    fn audio(stream: u32, number: u32) -> Event {
        Event::Sound(
            stream::sound::Packet {
                stream,
                number,
                opus: Bytes::from_static(b"sound"),
            },
            Instant::now(),
        )
    }

    fn listen(live: &mut Live, pipe: &Pipe, selection: u32, stream: Option<u32>) {
        live.message(&pipe.viewer, ToWindow::Listen { selection, stream });
    }

    fn heard(pipe: &Pipe) -> Vec<(u32, u32)> {
        pipe.mailbox
            .waiting
            .lock()
            .unwrap()
            .sound
            .iter()
            .map(|(_, message)| {
                let packet = stream::sound::Packet::decode(message).unwrap();
                (packet.stream, packet.number)
            })
            .collect()
    }

    #[tokio::test]
    async fn listening_belongs_to_a_watch_and_never_takes_control() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let local = join_from(&mut live, "computer", "me", true).await;
        watch_hosting(&mut live, "computer", view(800, 600), true, true).await;
        let mut phone = watching(&mut live, "phone").await;
        let idle = join(&mut live, "tablet").await;
        listen(&mut live, &idle, 1, Some(1));
        assert!(live.sound.is_none());
        let now = Instant::now();
        live.listen("phone", 1, Some(9), now - Duration::from_millis(20));
        let stream = live.sound.unwrap();
        let before = now - Duration::from_millis(10);
        live.listen("computer", 1, Some(5), before);
        let packet = stream::sound::Packet {
            stream,
            number: 0,
            opus: Bytes::from_static(b"sound"),
        };
        live.handle(Event::Sound(packet, before)).await;
        live.handle(audio(stream, 1)).await;
        assert_eq!(heard(&phone), [(9, 0), (9, 1)]);
        assert_eq!(heard(&local), [(5, 1)]);
        assert!(heard(&idle).is_empty());
        assert!(live.in_control("computer"));
        listen(&mut live, &local, 1, None);
        live.handle(audio(stream, 2)).await;
        assert!(heard(&local).is_empty());
        assert_eq!(heard(&phone).len(), 3);
        let replacement = watching(&mut live, "phone").await;
        assert!(live.sound.is_none());
        assert!(phone.receive().await.is_none());
        listen(&mut live, &replacement, 1, Some(10));
        live.handle(audio(stream, 3)).await;
        assert!(heard(&replacement).is_empty());
        assert_ne!(live.sound.unwrap(), stream);
    }

    #[tokio::test]
    async fn sound_drops_stale_packets_and_cannot_follow_a_coalesced_switch() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let phone = watching(&mut live, "phone").await;
        listen(&mut live, &phone, 1, Some(11));
        let stream = live.sound.unwrap();
        for number in 0..6 {
            live.handle(audio(stream, number)).await;
        }
        assert_eq!(heard(&phone), [(11, 2), (11, 3), (11, 4), (11, 5)]);
        let mut tabs = live.reported.clone();
        tabs[0].selection = Some(3);
        live.tabs(tabs, Some(5));
        assert_eq!(newest(&phone).unwrap().selection, Some(3));
        listen(&mut live, &phone, 1, Some(12));
        live.handle(audio(stream, 6)).await;
        assert!(live.sound.is_none());
        assert!(heard(&phone).is_empty());
        listen(&mut live, &phone, 3, Some(13));
        listen(&mut live, &phone, 1, None);
        assert!(live.sound.is_some());
        phone.mailbox.listen(
            Bytes::from_static(b"old"),
            Instant::now() - SOUND_LIFETIME * 2,
        );
        assert!(phone.mailbox.next().is_none());
    }

    #[tokio::test]
    async fn a_full_command_queue_retries_only_the_last_listening_choice() {
        let mut live = live();
        let (engine, mut commands) = Engine::idle_with_commands();
        live.engine = engine;
        live.handle(open_tab(5)).await;
        let phone = watching(&mut live, "phone").await;
        while live.engine.try_command(ToEngine::Still { window: 1 }) {}
        listen(&mut live, &phone, 1, Some(1));
        listen(&mut live, &phone, 1, None);
        listen(&mut live, &phone, 1, Some(2));
        assert!(live.sent_sound.is_none());
        while commands.try_recv().is_ok() {}
        live.tick();
        assert!(matches!(
            commands.try_recv(),
            Ok(ToEngine::Listen {
                selection: 1,
                stream: Some(2),
                ..
            })
        ));
        while live.engine.try_command(ToEngine::Still { window: 1 }) {}
        listen(&mut live, &phone, 1, None);
        live.handle(audio(2, 1)).await;
        assert!(heard(&phone).is_empty());
        while commands.try_recv().is_ok() {}
        live.tick();
        assert!(matches!(
            commands.try_recv(),
            Ok(ToEngine::Listen {
                selection: 1,
                stream: None,
                ..
            })
        ));
    }

    fn picture(kind: FrameKind, data: &'static [u8]) -> Encoded {
        Encoded {
            codec: Codec::H264,
            detail: None,
            kind,
            mark: None,
            region: None,
            data: Bytes::from_static(data),
        }
    }

    fn coded_frame(codec: Codec, kind: FrameKind) -> Event {
        Event::Frame(EncodedFrame {
            window: 1,
            still: false,
            picture: Encoded {
                codec,
                ..picture(kind, b"\0\0\0\x01picture")
            },
        })
    }

    fn video_frame(kind: FrameKind) -> Event {
        coded_frame(Codec::H264, kind)
    }

    fn key_frame() -> Event {
        video_frame(FrameKind::Key)
    }

    fn pictures(pipe: &mut Pipe) -> Vec<(u32, u8)> {
        std::iter::from_fn(|| pipe.mailbox.pictures.take())
            .map(|message| {
                let id = u32::from_be_bytes(message[1..5].try_into().unwrap());
                (id, message[5])
            })
            .collect()
    }

    #[tokio::test]
    async fn leaving_video_retires_unread_frames_before_the_local_layer_takes_over() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let mut local = join_from(&mut live, "desktop", "ana", true).await;
        let _phone = watching(&mut live, "phone").await;
        watch_hosting(&mut live, "desktop", view(900, 700), true, false).await;
        live.handle(key_frame()).await;
        watch_hosting(&mut live, "desktop", view(900, 700), true, true).await;
        assert!(pictures(&mut local).is_empty());
        live.seats.remove("desktop");
        local.mailbox.take();
        assert_eq!(local.receive().await, None);
        assert_eq!(local.receive().await, None);
    }

    #[tokio::test]
    async fn a_navigation_waiting_for_attachment_stays_with_its_tab_and_controller() {
        let mut live = live();
        let _phone = watching(&mut live, "phone").await;
        let _laptop = watching(&mut live, "laptop").await;
        let open = || {
            Input::Browser(Act::Open {
                address: "https://example.org/".into(),
            })
        };
        live.input("phone", open());
        live.handle(open_tab(5)).await;
        assert!(live.control.as_ref().unwrap().navigation.is_some());
        live.handle(open_tab(6)).await;
        assert!(live.control.as_ref().unwrap().navigation.is_none());
        live.input("phone", open());
        live.acted("laptop");
        assert!(live.control.as_ref().unwrap().navigation.is_none());
        live.input("laptop", open());
        live.driven(true);
        assert!(live.control.as_ref().unwrap().navigation.is_none());
    }

    #[tokio::test]
    async fn attachment_can_finish_without_a_new_tab_list_or_a_second_navigation() {
        let mut live = live();
        let phone = watching(&mut live, "phone").await;
        live.handle(open_tab(5)).await;
        let mut tabs = live.reported.clone();
        tabs[0].target = Some("waiting".into());
        live.tabs(tabs.clone(), Some(5));
        for address in ["https://example.org/one", "https://example.org/two"] {
            live.input(
                "phone",
                Input::Browser(Act::Open {
                    address: address.into(),
                }),
            );
        }
        live.input("phone", Input::Browser(Act::Reload));
        assert!(matches!(
            &live.control.as_ref().unwrap().navigation,
            Some(Navigation::Open(address)) if address == "https://example.org/two"
        ));
        newest(&phone);
        live.engine
            .attached(&json!({"sessionId":"page","targetInfo":{"targetId":"waiting"}}));
        live.tabs(tabs, Some(5));
        assert!(live.control.as_ref().unwrap().navigation.is_none());
        assert!(newest(&phone).is_none());
    }

    fn attached(engine: &Engine, id: i64) -> EngineTab {
        let target = format!("target{id}");
        engine.attached(&json!({
            "sessionId": format!("session{id}"),
            "targetInfo": {"targetId": target},
        }));
        let Event::Tabs { mut tabs, .. } = open_tab(id) else {
            unreachable!()
        };
        let mut tab = tabs.pop().unwrap();
        tab.target = Some(target);
        tab
    }

    fn navigate(live: &mut Live) {
        live.input(
            "phone",
            Input::Browser(Act::Open {
                address: "https://example.org/arrival".to_owned(),
            }),
        );
    }

    fn destinations(messages: &mut mpsc::Receiver<String>) -> Vec<String> {
        let mut pages = Vec::new();
        while let Ok(text) = messages.try_recv() {
            let command: serde_json::Value = serde_json::from_str(&text).unwrap();
            if command["method"] == "Page.navigate" {
                assert_eq!(command["params"]["url"], "https://example.org/arrival");
                pages.push(command["sessionId"].as_str().unwrap().to_owned());
            }
        }
        pages
    }

    #[tokio::test]
    async fn switching_and_navigating_in_one_batch_survives_both_queues_being_full() {
        let mut live = live();
        let (engine, mut commands, mut messages) = Engine::idle_with_queues();
        let tabs = vec![attached(&engine, 1), attached(&engine, 2)];
        live.engine = engine;
        live.tabs(tabs.clone(), Some(1));
        while live.engine.try_command(ToEngine::Still { window: 1 }) {}
        live.input("phone", Input::Browser(Act::Tab { id: "2".into() }));
        navigate(&mut live);
        assert!(destinations(&mut messages).is_empty());
        commands.try_recv().unwrap();
        live.tick();
        let mut activations = Vec::new();
        while let Ok(command) = commands.try_recv() {
            if let ToEngine::Activate { tab } = command {
                activations.push(tab);
            }
        }
        assert_eq!(activations, [2]);
        while live.engine.devtools().try_send("test", &json!({}), None) {}
        live.tabs(tabs, Some(2));
        assert!(destinations(&mut messages).is_empty());
        live.tick();
        live.tick();
        assert_eq!(destinations(&mut messages), ["session2"]);
    }

    #[tokio::test]
    async fn a_new_address_waits_for_its_own_tab_even_when_a_popup_appears_first() {
        let mut live = live();
        let (engine, mut commands, mut messages) = Engine::idle_with_queues();
        let mut tabs = vec![attached(&engine, 1)];
        live.engine = engine;
        live.tabs(tabs.clone(), Some(1));
        live.input("phone", Input::Browser(Act::NewTab));
        navigate(&mut live);
        let ToEngine::NewTab { ask: Some(ask), .. } = commands.try_recv().unwrap() else {
            panic!("expected a new tab request")
        };
        tabs.push(attached(&live.engine, 2));
        live.tabs(tabs.clone(), Some(2));
        live.engine.tab_opened(ask, "target3".into());
        live.tick();
        assert!(destinations(&mut messages).is_empty());
        tabs.push(attached(&live.engine, 3));
        live.tabs(tabs, Some(3));
        assert_eq!(destinations(&mut messages), ["session3"]);
    }

    #[tokio::test]
    async fn a_missing_destination_discards_its_address_instead_of_navigating_the_previous_tab() {
        let mut live = live();
        let (engine, _commands, mut messages) = Engine::idle_with_queues();
        let mut tabs = vec![attached(&engine, 1), attached(&engine, 2)];
        live.engine = engine;
        live.tabs(tabs.clone(), Some(1));
        live.input("phone", Input::Browser(Act::Tab { id: "2".into() }));
        navigate(&mut live);
        tabs.pop();
        live.tabs(tabs, Some(1));
        live.tick();
        assert!(destinations(&mut messages).is_empty());
        let control = live.control.as_ref().unwrap();
        assert!(control.navigation.is_none() && control.selection.is_none());
    }

    fn sent_input(messages: &mut mpsc::Receiver<String>) -> Vec<serde_json::Value> {
        std::iter::from_fn(|| messages.try_recv().ok())
            .map(|text| serde_json::from_str::<serde_json::Value>(&text).unwrap())
            .filter(|message| message["method"].as_str().unwrap().starts_with("Input."))
            .collect()
    }

    #[tokio::test]
    async fn pointer_motion_is_for_other_people_only_and_coalesces_per_viewer() {
        let mut live = live();
        let phone = watching_of(&mut live, "phone", "ana").await;
        let mac = watching_of(&mut live, "mac", "ana").await;
        live.publish();
        newest(&phone);
        newest(&mac);
        live.point("phone", 10., 20.);
        assert!(live.moved.is_empty());
        let mut bob = watching(&mut live, "bob").await;
        assert_eq!(newest(&bob).unwrap().pointers[0].x, 10.);
        let observer = live.published.subscribe();
        for x in 1..=80 {
            live.point("phone", f64::from(x), 22.);
            live.point("mac", 60., f64::from(x));
            if x % 2 == 0 {
                live.publish_motion();
            }
        }
        assert!(!observer.has_changed().unwrap());
        assert!(newest(&phone).is_none());
        assert!(newest(&mac).is_none());
        let message = bob.receive().await.unwrap();
        let delta: serde_json::Value = viewer::from_json(&message).unwrap();
        assert_eq!(
            delta,
            json!({"motion":[
                {"viewer":"phone","person":"ana","name":"ana","x":80.,"y":22.},
                {"viewer":"mac","person":"ana","name":"ana","x":60.,"y":80.}
            ]})
        );
        live.point("phone", 80., 22.);
        assert!(live.moved.is_empty());
        assert!(newest(&bob).is_none());
    }

    #[tokio::test]
    async fn pointer_motion_cannot_displace_a_picker_copy_or_next_tab() {
        let mut live = live();
        let ana = watching(&mut live, "ana").await;
        let bob = watching(&mut live, "bob").await;
        open_chooser(&mut live, 1, true).await;
        live.copy("notes");
        live.new_icons.insert("1".into(), "icon".into());
        live.publish();
        live.point("bob", 8., 9.);
        live.publish_motion();
        live.point("bob", 88., 99.);
        live.publish_motion();
        let snapshot = newest(&ana).unwrap();
        assert_eq!(snapshot.pointers.len(), 1);
        assert_eq!(snapshot.pointers[0].x, 88.);
        assert_eq!(snapshot.copied.as_deref(), Some("notes"));
        assert_eq!(snapshot.icons["1"], "icon");
        assert!(snapshot.chooser.is_some());
        assert!(newest(&bob).unwrap().copied.is_none());
        live.point("bob", 71., 9.);
        live.publish_motion();
        live.handle(Event::Leave {
            viewer: "bob".into(),
            seat: bob.seat,
        })
        .await;
        live.tick();
        assert!(newest(&ana).unwrap().pointers.is_empty());
        let _back = watching(&mut live, "bob").await;
        live.point("bob", 117., 39.);
        live.publish_motion();
        live.tabs(vec![attached(&live.engine, 2)], Some(2));
        assert!(newest(&ana).unwrap().pointers.is_empty());
        assert!(live.moved.is_empty());
    }

    #[tokio::test]
    async fn continuous_motion_cannot_starve_a_slow_viewers_video() {
        let mut live = live();
        let _ana = watching(&mut live, "ana").await;
        let mut bob = watching(&mut live, "bob").await;
        drop(newest(&bob));
        let frame = viewer::unchanged();
        assert!(bob.mailbox.picture(frame.clone()));
        live.point("ana", 10., 20.);
        live.publish_motion();
        let _first = bob.receive().await;
        live.point("ana", 20., 30.);
        live.publish_motion();
        assert_eq!(bob.receive().await, Some(frame));
        live.publish();
        assert!(bob.mailbox.picture(viewer::unchanged()));
        let newest: serde_json::Value = viewer::from_json(&bob.receive().await.unwrap()).unwrap();
        assert!(newest.get("tabs").is_some());
    }

    #[tokio::test]
    async fn another_pointer_stays_visible_without_steering_or_ending_a_drag() {
        let mut live = live();
        let (engine, _commands, mut messages) = Engine::idle_with_queues();
        let tabs = vec![attached(&engine, 1)];
        live.engine = engine;
        live.tabs(tabs, Some(1));
        let _phone = watching(&mut live, "phone").await;
        let _tablet = watching(&mut live, "tablet").await;
        let key = |action| json!({"kind":"key","action":action,"key":"Shift","code":"ShiftLeft","keyCode":16});
        say(&mut live, "phone", key("down")).await;
        press(&mut live, "phone").await;
        let hover = json!({"kind":"mouse","action":"move","x":90,"y":20});
        say(&mut live, "tablet", hover).await;
        live.publish();
        assert!(
            live.state
                .pointers
                .iter()
                .any(|p| p.viewer == "tablet" && p.x == 90.)
        );
        let events = sent_input(&mut messages);
        assert_eq!(events.len(), 2, "{events:?}");

        press(&mut live, "tablet").await;
        let release =
            json!({"kind":"mouse","action":"release","x":1,"y":1,"button":"left","clicks":1});
        say(&mut live, "phone", release.clone()).await;
        say(&mut live, "phone", key("up")).await;
        say(&mut live, "tablet", release).await;
        let events = sent_input(&mut messages);
        let kinds: Vec<_> = events
            .iter()
            .map(|v| v["params"]["type"].as_str().unwrap_or("cancel"))
            .collect();
        assert_eq!(
            kinds,
            [
                "cancel",
                "mouseMoved",
                "mouseReleased",
                "keyUp",
                "mousePressed",
                "mouseReleased"
            ]
        );
        assert_eq!(events[0]["method"], "Input.cancelDragging");
        assert_eq!(events[1]["params"]["buttons"], 0);
        assert!(events[2]["params"]["x"].as_f64().unwrap() < 0.);
        assert_eq!(events[5]["params"]["x"], 1.);
    }

    #[tokio::test]
    async fn a_press_without_full_cancellation_capacity_preserves_existing_releases() {
        let mut live = live();
        let (engine, _commands, mut messages) = Engine::idle_with_queues();
        let tab = attached(&engine, 1);
        live.engine = engine;
        live.tabs(vec![tab], Some(1));
        let _phone = watching(&mut live, "phone").await;
        say(
            &mut live,
            "phone",
            json!({"kind":"key","action":"down","key":"Shift","code":"ShiftLeft","keyCode":16}),
        )
        .await;
        assert_eq!(sent_input(&mut messages).len(), 1);
        let mut slots: Vec<_> = std::iter::from_fn(|| live.engine.devtools().reserve()).collect();
        slots.truncate(slots.len() - 3);
        press(&mut live, "phone").await;
        assert!(!live.device.dragging());
        assert!(sent_input(&mut messages).is_empty());
        assert_eq!(messages.capacity(), 3);
        live.interrupt_input();
        let events = sent_input(&mut messages);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["params"]["type"], "keyUp");
        drop(slots);
        assert_eq!(messages.capacity(), messages.max_capacity());
    }

    #[tokio::test]
    async fn interrupted_buttons_and_keys_have_room_to_end_on_the_original_page() {
        for end in [
            "leave", "replace", "switch", "select", "agent", "cancel", "up",
        ] {
            let mut live = live();
            let (engine, _commands, mut messages) = Engine::idle_with_queues();
            let tabs = vec![attached(&engine, 1), attached(&engine, 2)];
            live.engine = engine;
            live.tabs(tabs.clone(), Some(1));
            let phone = watching(&mut live, "phone").await;
            let _other = watching(&mut live, "other").await;
            let shift = |action| json!({"kind":"key","action":action,"key":"Shift","code":"ShiftLeft","keyCode":16});
            for _ in 0..2 {
                say(&mut live, "phone", shift("down")).await;
            }
            press(&mut live, "phone").await;
            say(&mut live, "other", json!({"kind":"cancelInput"})).await;
            live.driven(false);
            assert_eq!(sent_input(&mut messages).len(), 3);
            assert!(live.in_control("phone"));
            while live.engine.devtools().try_send("busy", &json!({}), None) {}
            match end {
                "leave" => {
                    live.handle(Event::Leave {
                        viewer: "phone".to_owned(),
                        seat: phone.seat,
                    })
                    .await;
                }
                "replace" => {
                    let _new = watching(&mut live, "phone").await;
                }
                "switch" => {
                    live.tabs(tabs, Some(2));
                }
                "select" => {
                    live.input("phone", Input::Browser(Act::Tab { id: "2".into() }));
                }
                "agent" => {
                    let (ready, done) = oneshot::channel();
                    live.handle(Event::Driven {
                        acting: true,
                        ready,
                    })
                    .await;
                    done.await.unwrap();
                }
                "cancel" => say(&mut live, "phone", json!({"kind":"cancelInput"})).await,
                "up" => {
                    say(&mut live, "phone", json!({"kind":"mouse","action":"release","x":10,"y":20,"button":"left","clicks":1})).await;
                    say(&mut live, "phone", shift("up")).await;
                }
                _ => unreachable!(),
            }
            let events = sent_input(&mut messages);
            assert_eq!(events.len(), if end == "up" { 2 } else { 4 }, "{end}");
            assert!(events.iter().all(|v| v["sessionId"] == "session1"));
            assert_eq!(events[events.len() - 2]["params"]["type"], "mouseReleased");
            assert_eq!(events.last().unwrap()["params"]["type"], "keyUp");
            assert!(live.device.idle());
            if live.seats.contains_key("phone") {
                say(&mut live, "phone", shift("up")).await;
                say(&mut live, "phone", json!({"kind":"cancelInput"})).await;
                assert!(sent_input(&mut messages).is_empty());
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_pending_switch_never_pastes_into_the_old_page_or_replays_after_timeout() {
        let mut live = live();
        let (engine, _commands, mut messages) = Engine::idle_with_queues();
        let tabs = vec![attached(&engine, 1), attached(&engine, 2)];
        live.engine = engine;
        live.tabs(tabs.clone(), Some(1));
        while messages.try_recv().is_ok() {}
        live.input("phone", Input::Browser(Act::Tab { id: "2".into() }));
        let paste = || {
            Input::Device(viewer::Input::Text {
                text: "test".to_owned(),
            })
        };
        live.input("phone", paste());
        navigate(&mut live);
        assert!(messages.try_recv().is_err());
        tokio::time::advance(ATTACH_LIMIT).await;
        live.tabs(tabs, Some(2));
        live.tick();
        assert!(messages.try_recv().is_err());
        live.input("phone", paste());
        let command: serde_json::Value =
            serde_json::from_str(&messages.try_recv().unwrap()).unwrap();
        assert_eq!(command["method"], "Input.insertText");
        assert_eq!(command["sessionId"], "session2");
    }

    #[tokio::test]
    async fn tab_actions_are_scoped_to_the_current_window() {
        let mut live = live();
        let (engine, mut commands) = Engine::idle_with_commands();
        live.engine = engine;
        live.handle(open_tab(5)).await;
        live.acted("phone");
        for id in ["8", "5"] {
            live.act("phone", Act::Tab { id: id.into() });
            live.act("phone", Act::CloseTab { id: id.into() });
        }
        assert!(matches!(
            commands.try_recv(),
            Ok(ToEngine::Activate { tab: 5 })
        ));
        assert!(matches!(
            commands.try_recv(),
            Ok(ToEngine::CloseTab { tab: 5 })
        ));
        assert!(commands.try_recv().is_err());
    }

    #[tokio::test]
    async fn active_title_and_tab_changes_reach_the_viewer_before_the_next_tick() {
        let mut live = live();
        let phone = watching(&mut live, "phone").await;
        newest(&phone);
        live.handle(open_tab(5)).await;
        assert_eq!(newest(&phone).unwrap().tabs[0].id, "5");
        let mut tabs = live.reported.clone();
        tabs[0].title = "Saved".to_owned();
        live.tabs(tabs.clone(), Some(5));
        assert_eq!(newest(&phone).unwrap().tabs[0].title, "Saved");
        live.tabs(tabs, Some(5));
        live.tick();
        assert!(newest(&phone).is_none());
    }

    #[tokio::test]
    async fn a_full_command_queue_does_not_revive_a_retired_capture_on_return() {
        let mut live = live();
        let (engine, mut commands) = Engine::idle_with_commands();
        live.engine = engine;
        live.handle(open_tab(5)).await;
        let _phone = watching(&mut live, "phone").await;
        while live.engine.try_command(ToEngine::Still { window: 1 }) {}
        live.handle(open_tab(9)).await;
        live.handle(open_tab(5)).await;
        while commands.try_recv().is_ok() {}
        live.tick();
        let captures: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(|command| match command {
                ToEngine::Capture { tab, .. } => Some(tab),
                _ => None,
            })
            .collect();
        assert_eq!(captures, [5]);
    }

    #[tokio::test]
    async fn a_full_picture_queue_has_room_for_the_first_frame_after_switching_tabs() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let mut phone = watching(&mut live, "phone").await;
        for _ in 0..3 {
            live.handle(key_frame()).await;
        }
        live.handle(open_tab(9)).await;
        live.handle(key_frame()).await;
        live.handle(open_tab(5)).await;
        live.handle(key_frame()).await;
        assert_eq!(pictures(&mut phone), [(5, KEY)]);
    }

    #[tokio::test]
    async fn a_full_command_queue_retries_only_the_current_tab_and_size() {
        let mut live = live();
        let (engine, mut commands) = Engine::idle_with_commands();
        live.engine = engine;
        while live.engine.try_command(ToEngine::Still { window: 1 }) {}
        live.handle(open_tab(5)).await;
        let _phone = watching(&mut live, "phone").await;
        live.handle(open_tab(9)).await;
        reshape(&mut live, "phone", view(960, 720)).await;
        while commands.try_recv().is_ok() {}
        live.tick();
        let mut captures = Vec::new();
        let mut sizes = Vec::new();
        while let Ok(command) = commands.try_recv() {
            match command {
                ToEngine::Capture { tab, .. } => captures.push(tab),
                ToEngine::Resize { size, .. } => sizes.push(size),
                _ => {}
            }
        }
        assert_eq!(captures, [9]);
        assert_eq!(sizes, [view(960, 720)]);
    }

    #[tokio::test]
    async fn simultaneous_viewers_share_the_first_picture_on_startup() {
        let mut live = live();
        let (engine, mut commands) = Engine::idle_with_commands();
        live.engine = engine;
        live.handle(open_tab(5)).await;
        let mut phone = watching(&mut live, "phone").await;
        let mut tablet = watching(&mut live, "tablet").await;
        let full_pictures = std::iter::from_fn(|| commands.try_recv().ok())
            .filter(|command| {
                matches!(
                    command,
                    ToEngine::Capture { .. }
                        | ToEngine::Encoder {
                            command: EncoderCommand::Keyframe,
                            ..
                        }
                )
            })
            .count();
        assert_eq!(full_pictures, 1);
        live.handle(key_frame()).await;
        assert_eq!(pictures(&mut phone), [(1, KEY)]);
        assert_eq!(pictures(&mut tablet), [(1, KEY)]);
    }

    #[tokio::test]
    async fn switching_tabs_and_navigation_retire_the_current_picture() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let mut phone = watching(&mut live, "phone").await;
        live.handle(key_frame()).await;
        live.handle(open_tab(7)).await;
        assert!(pictures(&mut phone).is_empty());
        let mut tablet = watching(&mut live, "tablet").await;
        assert!(pictures(&mut tablet).is_empty());
        live.handle(key_frame()).await;
        assert_eq!(pictures(&mut tablet), [(2, KEY)]);
        let mut tabs = live.reported.clone();
        tabs[0].address = "https://example.org/next".into();
        live.tabs(tabs, Some(7));
        let mut laptop = watching(&mut live, "laptop").await;
        assert!(pictures(&mut laptop).is_empty());
        live.handle(key_frame()).await;
        assert_eq!(pictures(&mut laptop), [(3, KEY)]);
    }

    #[tokio::test]
    async fn a_local_layer_failure_keeps_the_remote_link_in_charge_of_video_rate() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let _mac = join_from(&mut live, "mac", "ana", true).await;
        watch_hosting(&mut live, "mac", view(900, 700), true, true).await;
        let _phone = watching_of(&mut live, "phone", "ana").await;
        assert!(live.in_control("mac"));
        live.message("phone", ToWindow::Rate { bitrate: 3_000_000 });
        assert_eq!(live.flow.bitrate(), 3_000_000);
        live.handle(Event::NoLayer).await;
        assert!(live.in_control("mac"));
        assert!(!live.seats["mac"].hosts_layer());
        live.message("phone", ToWindow::Rate { bitrate: 1_500_000 });
        assert_eq!(live.flow.bitrate(), 1_500_000);
        live.tick();
        assert_eq!(live.flow.bitrate(), 1_500_000);
    }

    #[tokio::test]
    async fn controller_rate_cuts_reach_the_browser_without_a_tick() {
        let mut live = live();
        let (engine, mut commands) = Engine::idle_with_commands();
        live.engine = engine;
        live.handle(open_tab(5)).await;
        let _phone = watching(&mut live, "phone").await;
        let _tablet = watching(&mut live, "tablet").await;
        live.tick();
        while commands.try_recv().is_ok() {}
        for (viewer, bitrate) in [
            ("phone", 6_000_000),
            ("tablet", 500_000),
            ("phone", 2_000_000),
            ("phone", 2_000_000),
            ("phone", 4_000_000),
        ] {
            live.message(viewer, ToWindow::Rate { bitrate });
        }
        let mut rates = Vec::new();
        while let Ok(command) = commands.try_recv() {
            if let ToEngine::Encoder {
                command: EncoderCommand::Bitrate(bitrate),
                ..
            } = command
            {
                rates.push(bitrate);
            }
        }
        assert_eq!(rates, [6_000_000, 2_000_000]);
        while live.engine.try_command(ToEngine::Still { window: 1 }) {}
        for bitrate in [1_500_000, 1_000_000] {
            live.message("phone", ToWindow::Rate { bitrate });
        }
        while commands.try_recv().is_ok() {}
        live.tick();
        assert!(matches!(
            commands.try_recv(),
            Ok(ToEngine::Encoder {
                command: EncoderCommand::Bitrate(1_000_000),
                ..
            })
        ));
    }

    #[tokio::test]
    async fn choosing_a_watched_tab_again_preserves_the_decoder_and_transport_feedback() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let mut phone = watching(&mut live, "phone").await;
        live.handle(key_frame()).await;
        assert_eq!(pictures(&mut phone), [(1, KEY)]);
        live.message("phone", ToWindow::Rate { bitrate: 1_000_000 });
        look(&mut live, "phone", view(800, 600)).await;
        live.handle(video_frame(FrameKind::Delta)).await;
        assert_eq!(pictures(&mut phone), [(2, 0)]);
        live.flow.steer(Some("phone"), Instant::now());
        assert_eq!(live.flow.bitrate(), 1_000_000);

        let mut fresh = watching(&mut live, "phone").await;
        live.handle(video_frame(FrameKind::Delta)).await;
        assert!(pictures(&mut fresh).is_empty());
        live.handle(key_frame()).await;
        assert_eq!(pictures(&mut fresh), [(4, KEY)]);
    }

    #[tokio::test]
    async fn a_repair_carries_the_latest_reference_through_one_command_slot() {
        for (space, switch) in [(true, false), (false, false), (false, true)] {
            let mut live = live();
            let (engine, mut commands) = Engine::idle_with_commands();
            live.engine = engine;
            live.handle(open_tab(5)).await;
            let mut phone = join(&mut live, "phone").await;
            live.message(
                "phone",
                ToWindow::Watch {
                    size: view(800, 600),
                    decoders: vec![Decoder {
                        detail: false,
                        codec: Codec::Hevc,
                        hardware: true,
                    }],
                    anchors: true,
                    opened: true,
                    layer: false,
                    chooser: None,
                },
            );
            let Event::Frame(mut key) = coded_frame(Codec::Hevc, FrameKind::Key) else {
                unreachable!()
            };
            key.picture.mark = Some(42);
            live.frame(key);
            assert_eq!(pictures(&mut phone).len(), 1);
            live.message("phone", ToWindow::Ack { frame: 1 });
            live.handle(coded_frame(Codec::Hevc, FrameKind::Delta))
                .await;
            assert_eq!(pictures(&mut phone).len(), 1);
            while live.engine.try_command(ToEngine::Still { window: 1 }) {}
            if space {
                commands.try_recv().unwrap();
            }
            live.message("phone", ToWindow::Lost { frame: 2 });
            let mut repairs = Vec::new();
            if switch {
                live.handle(open_tab(7)).await;
            }
            for _ in 0..3 {
                while let Ok(command) = commands.try_recv() {
                    match command {
                        ToEngine::Encoder {
                            command: EncoderCommand::Recover(marks),
                            ..
                        } => repairs.push(marks),
                        ToEngine::Encoder {
                            command: EncoderCommand::Held(_),
                            ..
                        } => panic!("confirmations must travel with recovery"),
                        _ => {}
                    }
                }
                live.tick();
            }
            if switch {
                assert!(repairs.is_empty());
            } else {
                assert_eq!(repairs, [vec![42]]);
            }
        }
    }

    #[tokio::test]
    async fn a_keyframe_that_the_transport_lost_stops_the_frames_that_need_it() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let mut phone = watching(&mut live, "phone").await;
        live.handle(key_frame()).await;
        assert_eq!(pictures(&mut phone), [(1, KEY)]);
        live.handle(Event::Message {
            seat: phone.seat,
            viewer: "phone".to_owned(),
            message: ToWindow::Lost { frame: 1 },
        })
        .await;
        live.handle(video_frame(FrameKind::Delta)).await;
        assert_eq!(pictures(&mut phone), Vec::<(u32, u8)>::new());
    }

    #[tokio::test]
    async fn only_a_view_on_the_browsers_computer_hosts_the_layer_and_learns_its_context() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let mut mac = join_from(&mut live, "mac", "ana", true).await;
        watch_hosting(&mut live, "mac", view(900, 700), true, true).await;
        let mut phone = join_from(&mut live, "phone", "ana", false).await;
        watch_hosting(&mut live, "phone", view(600, 1000), true, true).await;
        assert_eq!(
            (live.capturing, live.layering),
            (Feed::Current, Feed::Current)
        );

        live.show_layer(7, 1);
        assert_eq!(newest(&mac).and_then(|state| state.layer), Some(7));
        assert_eq!(newest(&phone).and_then(|state| state.layer), None);

        if !cfg!(target_os = "macos") {
            live.show_layer(7, 1);
            live.show_layer(7, 1);
            let paint = mac.mailbox.next().unwrap();
            assert_eq!(viewer::from_json(&paint), Some(json!({"paint": true})));
            assert!(mac.mailbox.next().is_none());
            assert!(phone.mailbox.next().is_none());
        }

        live.handle(key_frame()).await;
        assert_eq!(pictures(&mut mac), Vec::<(u32, u8)>::new());
        assert_eq!(pictures(&mut phone), [(1, KEY)]);

        let again = join_from(&mut live, "mac", "ana", true).await;
        assert_eq!(newest(&again), None);
        watch_hosting(&mut live, "mac", view(900, 700), false, true).await;
        let welcome = newest(&again).unwrap();
        if cfg!(target_os = "macos") {
            assert_eq!(welcome.layer, Some(7));
        } else {
            assert_eq!((welcome.layer, welcome.layer_revision), (None, None));
            live.show_layer(7, 1);
            assert!(again.mailbox.next().is_none());
            live.show_layer(7, 2);
            let replacement = newest(&again).unwrap();
            assert_eq!(
                (replacement.layer, replacement.layer_revision),
                (Some(7), Some(2))
            );
            let remote = newest(&phone).unwrap();
            assert_eq!(
                (remote.layer, remote.layer_process, remote.layer_revision),
                (None, None, None)
            );
        }
    }

    #[tokio::test]
    async fn a_local_layer_needs_no_encoder_and_can_return_to_video_without_rejoining() {
        let mut live = live();
        live.handle(open_tab(5)).await;
        let local = join_from(&mut live, "desktop", "ana", true).await;
        watch_hosting(&mut live, "desktop", view(900, 700), true, true).await;
        assert_eq!((live.capturing, live.layering), (Feed::Off, Feed::Current));
        live.show_layer(27, 3);
        let state = newest(&local).unwrap();
        assert_eq!(state.layer, Some(27));
        assert_eq!(
            state.layer_process,
            (!cfg!(target_os = "macos")).then_some(42)
        );
        let phone = join_from(&mut live, "phone", "ana", false).await;
        watch_hosting(&mut live, "phone", view(600, 900), false, true).await;
        let state = newest(&phone).unwrap();
        assert_eq!((state.layer_process, state.layer), (None, None));
        assert_eq!(
            (live.capturing, live.layering),
            (Feed::Current, Feed::Current)
        );
        watch_hosting(&mut live, "desktop", view(900, 700), false, false).await;
        let state = newest(&local).unwrap();
        assert_eq!((state.layer_process, state.layer), (None, None));
        assert_eq!((live.capturing, live.layering), (Feed::Current, Feed::Off));
    }

    #[tokio::test]
    async fn a_drag_and_a_keystroke_each_allow_one_download() {
        let mut live = live();
        let tab = attached(&live.engine, 1);
        live.tabs(vec![tab], Some(1));
        let phone = watching(&mut live, "phone").await;
        press(&mut live, "phone").await;
        live.download_began("first".into(), "report.pdf".into());
        for action in ["move", "release"] {
            say(
                &mut live,
                "phone",
                json!({
                    "kind":"mouse", "action":action, "button":"left", "x":5, "y":5, "clicks":1
                }),
            )
            .await;
            live.download_began(action.into(), "extra.pdf".into());
        }
        for action in ["down", "up"] {
            say(
                &mut live,
                "phone",
                json!({
                    "kind":"key", "action":action, "key":"Enter", "code":"Enter", "keyCode":13
                }),
            )
            .await;
            live.download_began(action.into(), "report.pdf".into());
        }
        live.publish();
        let pending = newest(&phone).unwrap().downloads;
        assert_eq!(pending.len(), 2);
        assert_ne!(pending[0].id, pending[1].id);
        assert!(pending.iter().all(|entry| entry.name == "report.pdf"));
        live.delivered("first", None);
        live.delivered("down", Some("report 2.pdf".into()));
        live.publish();
        let saved = newest(&phone).unwrap().downloads;
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id, pending[1].id);
        assert_eq!(saved[0].path, "report 2.pdf");
    }

    #[tokio::test]
    async fn a_download_cannot_leave_the_folder_and_keeps_older_files() {
        let folder = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let first = downloads.path().join("first");
        let second = downloads.path().join("second");
        std::fs::write(&first, "one").unwrap();
        std::fs::write(&second, "two").unwrap();
        let (one, two) = tokio::join!(
            deliver(&first, folder.path(), "../../report.pdf"),
            deliver(&second, folder.path(), "report.pdf"),
        );
        let (one, two) = (one.unwrap(), two.unwrap());
        assert_ne!(one, two);
        assert!(folder.path().join("report.pdf").is_file());
        assert!(folder.path().join("report 2.pdf").is_file());
        assert_eq!(std::fs::read_to_string(one).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(two).unwrap(), "two");
    }

    #[tokio::test]
    async fn adblock_toggle_applies_before_reload_and_keeps_excluded_list_out_of_viewer_state() {
        let saved = Arc::new(Mutex::new(Vec::<crate::Privacy>::new()));
        let sink = Arc::clone(&saved);
        let initial = crate::Privacy {
            excluded_hosts: vec!["private.example".to_owned()],
            ..crate::Privacy::default()
        };
        let adblock = Arc::new(AdblockControl::new(
            initial,
            Some(Arc::new(move |privacy| {
                sink.lock().unwrap().push(privacy);
            })),
        ));
        let watch = adblock.watch();
        let (engine, mut commands) = Engine::idle_with_commands();
        let mut live = Live::new(
            engine,
            1,
            PathBuf::new(),
            watch::channel(State::default()).0,
            watch::channel(None).0,
            mpsc::channel(1).0.downgrade(),
            Arc::clone(&adblock),
            watch,
        );
        let viewer = watching(&mut live, "ana").await;
        live.handle(Event::Tabs {
            tabs: vec![EngineTab {
                id: 9,
                window: 1,
                target: None,
                title: "News".to_owned(),
                address: "https://News.Example.com/story".to_owned(),
                selection: Some(1),
                loading: false,
                blocked: 14,
            }],
            active: Some(9),
        })
        .await;
        live.publish();
        let first = newest(&viewer).unwrap();
        let encoded = serde_json::to_string(&first).unwrap();
        assert!(!encoded.contains("private.example"));
        assert_eq!(
            first.adblock,
            crate::Adblock {
                enabled: true,
                paused: false,
            }
        );
        assert_eq!(first.tabs[0].blocked, 14);
        while commands.try_recv().is_ok() {}

        say(
            &mut live,
            "ana",
            json!({ "kind": "adblock", "site": true, "enabled": false }),
        )
        .await;

        let updated = newest(&viewer).unwrap();
        assert_eq!(
            updated.adblock,
            crate::Adblock {
                enabled: true,
                paused: true,
            }
        );
        assert_eq!(
            saved.lock().unwrap().last().unwrap().excluded_hosts,
            vec!["news.example.com".to_owned(), "private.example".to_owned()]
        );
        assert_eq!(
            commands.try_recv().unwrap(),
            ToEngine::Adblock {
                enabled: true,
                excluded: vec!["news.example.com".to_owned(), "private.example".to_owned()],
            }
        );
        assert_eq!(commands.try_recv().unwrap(), ToEngine::Reload { tab: 9 });
    }
}
