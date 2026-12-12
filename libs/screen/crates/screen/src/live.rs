use std::{
    collections::HashMap,
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

use bytes::Bytes;
use stream::{
    Ask, Codec, Decoder, Encoded, Flow, Format, FrameKind, Pacer, Region, Size, Viewing,
    viewer::{self, Input, KeyAction, MouseAction, MouseButton, Viewer},
};
use tokio::{
    io::AsyncWriteExt as _,
    sync::{Notify, mpsc, oneshot, watch},
};

use crate::{
    host::{Reading, Showing, Started, Writing, desktop_ended},
    link::{
        self, Access, Away, FromHelper, MOST_CLIPBOARD, Message, Notice, Pointer, Shape, Source,
        Sources, ToHelper, Window,
    },
    wire::{State, ToScreen, Update},
};

const TICK: Duration = Duration::from_millis(100);
const HELPER_MESSAGES: usize = 256;
const RETRY_CAPTURE: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_mins(1);
const RENEW_IDLE: Duration = Duration::from_secs(3);
const ASK_SETTLES: Duration = Duration::from_secs(10);
const QUIT_LIMIT: Duration = Duration::from_secs(2);
const SMALLEST_REGION: f64 = 32.0;
const CONTROL: u8 = 2;
const META: u8 = 4;

fn tokio_now() -> Instant {
    tokio::time::Instant::now().into_std()
}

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
        message: ToScreen,
    },
    Leave {
        viewer: String,
        seat: u64,
    },
    Show(Wanted),
    Access(oneshot::Sender<Access>),
    /// Answers whether the question of control still waits for the screen.
    Ask(oneshot::Sender<bool>),
    /// Answers whether the helper ends, so that a new one reads a newer answer of macOS.
    Renew(oneshot::Sender<bool>),
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    Screen,
    Window(String),
}

#[derive(Default)]
pub(crate) struct Mailbox {
    pub(crate) pictures: viewer::Pictures,
    state: std::sync::Mutex<Waiting>,
    pub(crate) ready: Notify,
}

#[derive(Default)]
struct Waiting {
    update: Option<Update>,
    delivered: link::CursorCache<()>,
}

impl Mailbox {
    fn picture(&self, message: Bytes) -> bool {
        if !self.pictures.push(message) {
            return false;
        }
        self.ready.notify_one();
        true
    }

    fn put(&self, mut state: State, shape: Option<&Shape>) {
        let mut waiting = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shape) = shape
            && waiting.delivered.get(shape.id).is_none()
        {
            state.shapes.push(shape.clone());
        }
        let state = match waiting.update.take() {
            Some(Update::State(earlier)) => state.after(earlier),
            _ => state,
        };
        waiting.update = Some(Update::State(state));
        drop(waiting);
        self.ready.notify_one();
    }

    fn motion(&self, pointer: Option<Pointer>) {
        let mut waiting = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        // A move can hide the pointer but never introduces an unseen shape.
        if let Some(Update::State(state)) = waiting.update.as_mut() {
            state.pointer = pointer;
            if pointer.is_none() {
                state.shapes.clear();
            }
        } else {
            waiting.update = Some(Update::Motion { pointer });
        }
        drop(waiting);
        self.ready.notify_one();
    }

    pub(crate) fn take(&self) -> Option<Update> {
        let mut waiting = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let update = waiting.update.take()?;
        // Coalesced images never reached this viewer. Only remember ones taken for delivery.
        if let Update::State(state) = &update {
            for shape in &state.shapes {
                waiting.delivered.remember(shape.id, ());
            }
        }
        Some(update)
    }

    fn restart(&self) {
        self.pictures.retire();
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .delivered = link::CursorCache::default();
    }
}

struct Seat {
    viewer: Viewer,
    number: u64,
    _open: oneshot::Sender<()>,
    mailbox: Arc<Mailbox>,
    size: Option<Size>,
    decoders: Vec<Decoder>,
    anchors: bool,
    command_key: bool,
    watching: bool,
    look: Option<Region>,
    has_sources: bool,
}

#[derive(Default)]
struct Pressed {
    button: MouseButton,
    clicks: u8,
    at: (f64, f64),
    keys: Vec<(String, String, u32)>,
}

impl Pressed {
    fn idle(&self) -> bool {
        self.button == MouseButton::None && self.keys.is_empty()
    }

    // Reject unmatched releases even if the device has regained control since
    // the press (for example, after a source change).
    fn accept(&mut self, input: &Input) -> bool {
        match input {
            Input::Mouse {
                action,
                x,
                y,
                button,
                clicks,
                ..
            } => {
                match action {
                    MouseAction::Press => (self.button, self.clicks) = (*button, *clicks),
                    MouseAction::Release
                        if *button != self.button || self.button == MouseButton::None =>
                    {
                        return false;
                    }
                    MouseAction::Release => self.button = MouseButton::None,
                    MouseAction::Move if *button != MouseButton::None && *button != self.button => {
                        return false;
                    }
                    MouseAction::Move | MouseAction::Wheel => {}
                }
                self.at = (*x, *y);
            }
            Input::Key {
                action,
                key,
                code,
                key_code,
                ..
            } => {
                if let Some(index) = self.keys.iter().position(|(_, held, _)| held == code) {
                    self.keys.remove(index);
                } else if *action == KeyAction::Up {
                    return false;
                }
                if *action == KeyAction::Down {
                    self.keys.push((key.clone(), code.clone(), *key_code));
                }
            }
            Input::Text { .. } => {}
        }
        true
    }

    fn released(self) -> impl Iterator<Item = Input> {
        let (x, y) = self.at;
        let button = (self.button != MouseButton::None).then_some(Input::Mouse {
            action: MouseAction::Release,
            x,
            y,
            button: self.button,
            clicks: self.clicks,
            delta_x: 0.0,
            delta_y: 0.0,
            modifiers: 0,
        });
        let keys = self
            .keys
            .into_iter()
            .rev()
            .map(|(key, code, key_code)| Input::Key {
                action: KeyAction::Up,
                key,
                code,
                text: None,
                key_code,
                modifiers: 0,
            });
        button.into_iter().chain(keys)
    }
}

impl Seat {
    fn send(&self, codec: stream::Codec, message: Bytes) -> bool {
        codec.decoded_by(&self.decoders) && self.mailbox.picture(message)
    }

    fn viewing(&self) -> Option<Viewing<'_>> {
        self.watching.then_some(Viewing {
            decoders: &self.decoders,
            anchors: self.anchors,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Capture {
    source: Source,
    size: (f64, f64),
    region: Option<Region>,
    width: u32,
    height: u32,
    format: Format,
}

pub(crate) struct Calls {
    pub(crate) notice: Arc<dyn Fn(&[String]) -> Notice + Send + Sync>,
    pub(crate) stopped: Arc<dyn Fn() + Send + Sync>,
    pub(crate) problem: Arc<dyn Fn(&str) + Send + Sync>,
}

pub(crate) struct Live {
    helper: mpsc::Sender<ToHelper>,
    pending: Vec<ToHelper>,
    owner: Option<String>,
    owners: watch::Receiver<Option<String>>,
    child: Option<tokio::process::Child>,
    showing: Option<Showing>,
    encodable: Vec<Codec>,
    largest: (f64, f64),
    access: Access,
    away: Option<Away>,
    calls: Calls,
    flow: Flow,
    pacer: Pacer,
    seats: HashMap<String, Seat>,
    sources: Sources,
    source: Option<Source>,
    wanted: Wanted,
    chosen: bool,
    pointer: Option<Pointer>,
    copied: Option<String>,
    shapes: link::CursorCache<Shape>,
    control: Option<String>,
    pressed: Pressed,
    capture: Option<Capture>,
    generation: u64,
    capture_failed_at: Option<Instant>,
    failure: Option<String>,
    resizing: Option<(f64, f64)>,
    next_frame: u32,
    dirty: bool,
    idle_since: Option<Instant>,
    asked: Option<Instant>,
    access_waiters: Vec<oneshot::Sender<Access>>,
}

fn hover(input: &Input) -> bool {
    matches!(
        input,
        Input::Mouse {
            action: MouseAction::Move,
            button: MouseButton::None,
            modifiers: 0,
            ..
        }
    )
}

async fn write_commands(mut writer: Writing, mut commands: mpsc::Receiver<ToHelper>) {
    let hovering =
        |command: &ToHelper| matches!(command, ToHelper::Input { input } if hover(input));
    let mut pressed = false;
    while let Some(mut command) = commands.recv().await {
        // Only skip adjacent unsent hover positions. Preserve drag paths,
        // modifier transitions, wheel deltas and the last position before a click.
        while !pressed && hovering(&command) {
            let Ok(next) = commands.try_recv() else { break };
            if !hovering(&next) && writer.write_all(&link::json(&command)).await.is_err() {
                return;
            }
            command = next;
        }
        if let ToHelper::Input {
            input: Input::Mouse { action, .. },
        } = &command
        {
            match action {
                MouseAction::Press => pressed = true,
                MouseAction::Release => pressed = false,
                MouseAction::Move | MouseAction::Wheel => {}
            }
        }
        if writer.write_all(&link::json(&command)).await.is_err() {
            return;
        }
    }
}

impl Live {
    pub(crate) fn new(
        started: Started,
        wanted: Wanted,
        calls: Calls,
        owner: Option<String>,
        owners: watch::Receiver<Option<String>>,
    ) -> (Self, Reading) {
        let (helper, writing) = mpsc::channel(HELPER_MESSAGES);
        tokio::spawn(write_commands(started.writer, writing));
        let now = tokio_now();
        let live = Self {
            helper,
            pending: Vec::new(),
            owner,
            owners,
            child: started.child,
            showing: started.showing,
            encodable: started.encodable,
            largest: (f64::from(started.largest.0), f64::from(started.largest.1)),
            access: started.access,
            away: started.away,
            calls,
            flow: Flow::new(),
            pacer: Pacer::new(now),
            seats: HashMap::new(),
            sources: Sources::default(),
            source: None,
            wanted,
            chosen: false,
            pointer: None,
            copied: None,
            shapes: link::CursorCache::default(),
            control: None,
            pressed: Pressed::default(),
            capture: None,
            generation: 0,
            capture_failed_at: None,
            failure: None,
            resizing: None,
            next_frame: 0,
            dirty: false,
            idle_since: Some(now),
            asked: None,
            access_waiters: Vec::new(),
        };
        (live, started.reader)
    }

    pub(crate) async fn run(mut self, mut reader: Reading, mut events: mpsc::Receiver<Event>) {
        let (heard, mut hearing) = mpsc::channel(HELPER_MESSAGES);
        tokio::spawn(async move {
            while let Ok(Some(message)) = link::read::<FromHelper>(&mut reader).await {
                if heard.send(message).await.is_err() {
                    return;
                }
            }
        });
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut owners = self.owners.clone();
        let mut owners_open = true;
        loop {
            let going = tokio::select! {
                event = events.recv() => event.is_some_and(|event| self.handle(event)),
                message = hearing.recv() => message.is_some_and(|message| self.hear(message)),
                _ = tick.tick() => self.tick(),
                () = desktop_ended(&mut self.showing) => false,
                changed = owners.changed(), if owners_open => {
                    owners_open = changed.is_ok();
                    *owners.borrow_and_update() == self.owner
                }
            };
            if !going || !self.flush().await {
                break;
            }
        }
        self.seats.clear();
        self.release_inputs();
        self.say(ToHelper::Quit);
        self.flush().await;
        drop(self.helper);
        if let Some(mut child) = self.child.take() {
            drop(tokio::time::timeout(QUIT_LIMIT, child.wait()).await);
        }
    }

    fn handle(&mut self, event: Event) -> bool {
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
                        decoders: Vec::new(),
                        anchors: false,
                        command_key: false,
                        watching: false,
                        look: None,
                        has_sources: false,
                    },
                );
                if let Some(replaced) = replaced {
                    self.flow.leave(&replaced.viewer.id);
                    self.changed_watchers();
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
                if self
                    .seats
                    .get(&viewer)
                    .is_some_and(|left| left.number == seat)
                {
                    self.seats.remove(&viewer);
                    self.flow.leave(&viewer);
                    self.changed_watchers();
                }
            }
            Event::Show(wanted) => {
                self.wanted = wanted;
                self.chosen = false;
                self.show(self.pick());
            }
            Event::Access(reply) => {
                if self.access_waiters.is_empty() && self.helper.try_send(ToHelper::Look).is_err() {
                    let _ = reply.send(self.access);
                } else {
                    self.access_waiters.push(reply);
                }
            }
            Event::Ask(reply) => {
                let _ = reply.send(!self.access.screen && !self.access.input);
                self.asked = Some(tokio_now());
                self.say(ToHelper::Ask);
            }
            Event::Renew(reply) => {
                let renews = self.renews(tokio_now());
                let _ = reply.send(renews);
                return !renews;
            }
            Event::Stop => return false,
        }
        true
    }

    // Ending the helper must not end a question of macOS that it just asked.
    fn renews(&self, now: Instant) -> bool {
        !self.access.screen
            && self.seats.is_empty()
            && self.flow.is_empty()
            && self
                .asked
                .is_none_or(|at| now.duration_since(at) >= ASK_SETTLES)
            && self
                .idle_since
                .is_some_and(|since| now.duration_since(since) >= RENEW_IDLE)
    }

    fn message(&mut self, viewer: &str, message: ToScreen) {
        let now = tokio_now();
        match message {
            ToScreen::Watch {
                size,
                decoders,
                anchors,
                opened,
                command_key,
            } => {
                let Some(seat) = self.seats.get_mut(viewer) else {
                    return;
                };
                let start_video = seat.viewing()
                    != Some(Viewing {
                        decoders: &decoders,
                        anchors,
                    });
                seat.size = Some(size);
                seat.command_key = command_key;
                if start_video {
                    seat.mailbox.restart();
                    seat.decoders = decoders;
                    seat.anchors = anchors;
                    seat.watching = true;
                    seat.has_sources = false;
                    self.flow.seat(viewer, anchors, seat.viewer.local, now);
                }
                if opened {
                    self.raise_pace(now);
                }
                // Opening a second view should not interrupt a gesture. Its first
                // deliberate action can still take over immediately.
                if self.control.is_none() || (opened && self.pressed.idle()) {
                    self.take_control(viewer);
                }
                if start_video {
                    self.changed_watchers();
                    self.start_video(now);
                } else {
                    self.update_capture();
                    self.dirty = true;
                }
            }
            ToScreen::Ack { frame } => self.flow.ack(viewer, frame, now),
            ToScreen::Rate { bitrate } => {
                if let Some(bitrate) = self
                    .flow
                    .rate(viewer, bitrate, self.control.as_deref(), now)
                {
                    self.say(ToHelper::Bitrate { bitrate });
                }
            }
            ToScreen::Lost { frame } => {
                self.flow.lost(viewer, frame, now);
                self.ask_if_needed(now);
            }
            ToScreen::Keyframe => {
                let seats = &self.seats;
                if let Some(ask) = self.flow.reset(viewer, now, |viewer| queued(seats, viewer)) {
                    self.ask(ask);
                }
            }
            ToScreen::Size { size } => {
                if let Some(seat) = self.seats.get_mut(viewer) {
                    seat.size = Some(size);
                    self.update_capture();
                }
            }
            ToScreen::Input { input } => {
                if !self.access.input || !self.available() {
                    return;
                }
                self.input(viewer, input, now);
            }
            ToScreen::Show { source } => {
                if self.sources.size(source).is_some() {
                    self.raise_pace(now);
                    self.chosen = true;
                    self.show(Some(source));
                }
            }
            ToScreen::Clipboard { text } => {
                if self.available() && text.len() <= MOST_CLIPBOARD {
                    self.say(ToHelper::Clipboard { text });
                }
            }
            ToScreen::Look {
                source,
                region,
                claim,
            } => {
                if self.source != Some(source) {
                    return;
                }
                let look = region.and_then(|region| self.within(region));
                let Some(seat) = self.seats.get_mut(viewer).filter(|seat| seat.watching) else {
                    return;
                };
                seat.look = look;
                // Remember a spectator's latest size for their next turn. A
                // delayed layout update must never interrupt the active drag.
                if self.control.as_deref() != Some(viewer) {
                    if !claim || !self.available() {
                        return;
                    }
                    self.take_control(viewer);
                }
                self.raise_pace(now);
                self.update_capture();
            }
        }
    }

    fn input(&mut self, viewer: &str, input: Input, now: Instant) {
        let Some(seat) = self.seats.get(viewer).filter(|seat| seat.watching) else {
            return;
        };
        let input = if cfg!(target_os = "macos") || !seat.command_key {
            input
        } else {
            command_as_control(input)
        };
        let acts = !matches!(
            input,
            Input::Mouse {
                action: MouseAction::Move | MouseAction::Release,
                ..
            } | Input::Key {
                action: KeyAction::Up,
                ..
            }
        );
        if acts {
            if self.take_control(viewer) {
                self.update_capture();
            }
        } else if self.control.as_deref() != Some(viewer) && !(self.pressed.idle() && hover(&input))
        {
            // A second device may hover, but must not steer the controller's drag.
            return;
        }
        if !self.pressed.accept(&input) {
            return;
        }
        self.raise_pace(now);
        self.say(ToHelper::Input { input });
    }

    fn show(&mut self, source: Option<Source>) {
        if source != self.source {
            self.source = source;
            self.resizing = None;
            for seat in self.seats.values_mut() {
                seat.look = None;
            }
        }
        self.update_capture();
        self.dirty = true;
    }

    fn raise_pace(&mut self, now: Instant) {
        if let Some(pace) = self.pacer.acted(now) {
            self.say(ToHelper::Pace { pace });
        }
    }

    fn take_control(&mut self, viewer: &str) -> bool {
        if self.control.as_deref() == Some(viewer)
            || !self.seats.get(viewer).is_some_and(|seat| seat.watching)
        {
            return false;
        }
        self.release_inputs();
        self.control = Some(viewer.to_owned());
        self.dirty = true;
        true
    }

    fn hear(&mut self, message: Message<FromHelper>) -> bool {
        match message {
            Message::Frame {
                generation,
                picture,
            } => {
                if self.capture.is_some() && generation == self.generation {
                    self.frame(picture);
                }
            }
            Message::Said(said) => match said {
                FromHelper::Hello { .. } => {}
                FromHelper::Sources { sources } => {
                    let before = self.capture;
                    self.sources = sources;
                    for seat in self.seats.values_mut() {
                        seat.has_sources = false;
                    }
                    self.show(self.next_source());
                    if self.resizing.is_none() && reshaped(before, self.capture) {
                        self.resizing = before.map(|capture| capture.size);
                    }
                }
                FromHelper::Access { access } => {
                    let changed = access != self.access;
                    if self.access.input && !access.input {
                        self.release_inputs();
                    }
                    self.access = access;
                    for reply in self.access_waiters.drain(..) {
                        let _ = reply.send(access);
                    }
                    if changed {
                        self.capture_failed_at = None;
                        self.update_capture();
                        self.dirty = true;
                    }
                }
                FromHelper::Away { away } => {
                    self.away = away;
                    self.capture_failed_at = None;
                    self.update_capture();
                    self.dirty = true;
                }
                FromHelper::Pointer { generation, .. } | FromHelper::Copied { generation, .. }
                    if self.capture.is_none() || generation != self.generation => {}
                FromHelper::Pointer { pointer, .. } => {
                    if self.dirty
                        || pointer.is_some_and(|next| {
                            self.pointer.is_none_or(|at| at.shape != next.shape)
                        })
                    {
                        self.pointer = pointer;
                        self.publish();
                    } else if self.pointer != pointer {
                        self.pointer = pointer;
                        for seat in self.seats.values().filter(|seat| seat.watching) {
                            seat.mailbox.motion(pointer);
                        }
                    }
                }
                FromHelper::Shape { shape } => {
                    self.shapes.remember(shape.id, shape);
                }
                FromHelper::Copied { text, .. } => {
                    if text.len() <= MOST_CLIPBOARD {
                        self.copied = Some(text);
                        self.publish();
                    }
                }
                FromHelper::Stopped => {
                    (self.calls.stopped)();
                    return false;
                }
                FromHelper::Failed {
                    generation,
                    problem,
                } => {
                    if generation.is_some_and(|id| id != self.generation || self.capture.is_none())
                    {
                        return true;
                    }
                    if self.failure.as_ref() != Some(&problem) {
                        (self.calls.problem)(&format!("the screen's capture failed: {problem}"));
                        self.failure = Some(problem);
                    }
                    self.stop_video();
                    self.capture = None;
                    self.capture_failed_at = Some(tokio_now());
                }
                FromHelper::Unnoticed => (self.calls.problem)(
                    "nothing on the computer says who watches its screen: its desktop shows no tray and no notifications",
                ),
            },
        }
        true
    }

    fn tick(&mut self) -> bool {
        let now = tokio_now();
        if self
            .capture_failed_at
            .is_some_and(|at| now.duration_since(at) >= RETRY_CAPTURE)
        {
            self.capture_failed_at = None;
            self.update_capture();
        }
        if let Some(bitrate) = self.flow.steer(self.control.as_deref(), now) {
            self.say(ToHelper::Bitrate { bitrate });
        }
        if let Some(pace) = self.pacer.settle(now) {
            self.say(ToHelper::Pace { pace });
        }
        let hopeless = self.flow.hopeless(now);
        if !hopeless.is_empty() {
            for viewer in hopeless {
                self.seats.remove(&viewer);
            }
            self.changed_watchers();
        }
        let seats = &self.seats;
        for viewer in self.flow.unchanged(now, |viewer| queued(seats, viewer)) {
            if let Some(seat) = seats.get(&viewer) {
                seat.mailbox.picture(viewer::unchanged());
            }
        }
        self.ask_if_needed(now);
        let marks = self.flow.held();
        if !marks.is_empty() {
            self.say(ToHelper::Held { marks });
        }
        if self.dirty {
            self.publish();
        }
        if self.flow.is_empty() {
            let since = *self.idle_since.get_or_insert(now);
            return now.duration_since(since) < IDLE;
        }
        self.idle_since = None;
        true
    }

    fn release_inputs(&mut self) {
        let held = std::mem::take(&mut self.pressed);
        self.pending
            .extend(held.released().map(|input| ToHelper::Input { input }));
    }

    fn stop_video(&mut self) {
        // End held gestures before Stop or a new source. A later disconnect must
        // not replay these releases against a different capture.
        self.release_inputs();
        self.pointer = None;
        self.dirty = true;
        self.flow.stopped();
        for seat in self.seats.values() {
            seat.mailbox.pictures.retire();
        }
    }

    fn start_video(&mut self, now: Instant) {
        let seats = &self.seats;
        if self.capture.is_some()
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
        if self.capture.is_some()
            && let Some(ask) = self.flow.ask(now, |viewer| queued(seats, viewer))
        {
            self.ask(ask);
        }
    }

    fn ask(&mut self, ask: Ask) {
        self.say(match ask {
            Ask::Keyframe => ToHelper::Keyframe,
            Ask::Recover => ToHelper::Recover,
        });
    }

    fn say(&mut self, message: ToHelper) {
        self.pending.push(message);
    }

    // Drain one event before handling the next. A full pipe must not silently
    // drop a key-up, a button release or a change of capture source.
    async fn flush(&mut self) -> bool {
        for message in self.pending.drain(..) {
            match self.helper.try_send(message) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Closed(_)) => return false,
                Err(mpsc::error::TrySendError::Full(message)) => {
                    if !matches!(
                        tokio::time::timeout(QUIT_LIMIT, self.helper.send(message)).await,
                        Ok(Ok(()))
                    ) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn frame(&mut self, picture: Encoded) {
        self.failure = None;
        if self.resizing.is_some() && picture.kind == FrameKind::Key {
            self.resizing = None;
            self.publish();
        }
        let now = tokio_now();
        self.next_frame = self.next_frame.wrapping_add(1);
        let seats = &self.seats;
        if let Some(ask) = self.flow.broadcast(
            self.next_frame,
            picture,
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

    fn changed_watchers(&mut self) {
        if self
            .control
            .as_ref()
            .is_none_or(|control| !self.seats.get(control).is_some_and(|seat| seat.watching))
        {
            self.release_inputs();
            self.control = self
                .seats
                .iter()
                .filter(|(_, seat)| seat.watching)
                .min_by_key(|(_, seat)| seat.number)
                .map(|(viewer, _)| viewer.clone());
        }
        let mut names: Vec<String> = self
            .seats
            .values()
            .filter(|seat| seat.watching)
            .map(|seat| seat.viewer.name.clone())
            .collect();
        names.sort();
        names.dedup();
        let notice = (!names.is_empty()).then(|| (self.calls.notice)(&names));
        self.say(ToHelper::Notice { notice });
        self.update_capture();
        self.dirty = true;
    }

    fn pick(&self) -> Option<Source> {
        self.wanted_window().or_else(|| self.sources.main())
    }

    fn wanted_window(&self) -> Option<Source> {
        self.sources
            .windows
            .iter()
            .find(|window| self.wants(window))
            .map(|window| Source::Window { id: window.id })
    }

    fn wants(&self, window: &Window) -> bool {
        let Wanted::Window(words) = &self.wanted else {
            return false;
        };
        let words = words.to_lowercase();
        window.app.to_lowercase().contains(&words) || window.title.to_lowercase().contains(&words)
    }

    fn next_source(&self) -> Option<Source> {
        // A permission loss clears the list. Keep the selection private until the
        // helper lists sources again instead of replacing a window with the desktop.
        if !self.access.screen
            && self.sources.displays.is_empty()
            && self.sources.windows.is_empty()
        {
            return self.source;
        }
        let shown = self
            .source
            .filter(|source| self.sources.size(*source).is_some());
        let shows_wanted = shown.is_some_and(|source| match source {
            Source::Window { id } => self
                .sources
                .windows
                .iter()
                .any(|window| window.id == id && self.wants(window)),
            Source::Display { .. } => false,
        });
        match self.wanted_window() {
            Some(window) if !self.chosen && !shows_wanted => Some(window),
            _ => shown.or_else(|| self.pick()),
        }
    }

    fn within(&self, region: Region) -> Option<Region> {
        let (width, height, _) = self.sources.size(self.source?)?;
        let fit = |offset: f64, length: f64, whole: f64| {
            let length = length.clamp(SMALLEST_REGION.min(whole), whole);
            (offset.clamp(0.0, whole - length), length)
        };
        let (x, region_width) = fit(region.x, region.width, width);
        let (y, region_height) = fit(region.y, region.height, height);
        let whole = region_width >= width && region_height >= height;
        (!whole).then_some(Region {
            x,
            y,
            width: region_width,
            height: region_height,
        })
    }

    fn update_capture(&mut self) {
        let wanted = self.wanted_capture();
        if wanted == self.capture {
            return;
        }
        let previous = std::mem::replace(&mut self.capture, wanted);
        match wanted {
            Some(capture) => {
                // A late callback from another display or before lock can
                // outlive Stop. Resizing the same source keeps its encoder.
                let restart = previous.is_none_or(|old| old.source != capture.source);
                if restart {
                    self.generation = self.generation.wrapping_add(1);
                    if previous.is_some() {
                        self.stop_video();
                    }
                }
                if restart || previous.is_some_and(|old| old.format != capture.format) {
                    self.flow.keyframe_asked(tokio_now());
                } else {
                    self.flow.invalidate_picture();
                }
                self.say(ToHelper::Capture {
                    generation: self.generation,
                    source: capture.source,
                    size: capture.size,
                    region: capture.region,
                    width: capture.width,
                    height: capture.height,
                    format: capture.format,
                    bitrate: self.flow.bitrate(),
                    pace: self.pacer.pace(),
                });
            }
            None => {
                self.stop_video();
                self.say(ToHelper::Stop);
            }
        }
    }

    fn available(&self) -> bool {
        self.access.screen && self.away.is_none()
    }

    fn wanted_capture(&self) -> Option<Capture> {
        if !self.available() {
            return None;
        }
        if self.capture_failed_at.is_some() {
            return self.capture;
        }
        let source = self.source?;
        let (width, height, scale) = self.sources.size(source)?;
        let seat = self
            .control
            .as_ref()
            .and_then(|control| self.seats.get(control))
            .filter(|seat| seat.watching)?;
        let view = seat.size?;
        let whole = Region {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let look = seat.look.and_then(|look| self.within(look));
        // ScreenCaptureKit captures a window whole, so a zoomed window is captured larger.
        let region = match source {
            Source::Display { .. } => look,
            Source::Window { .. } => None,
        };
        let (width, height) = capture_size(
            view,
            look.unwrap_or(whole),
            region.unwrap_or(whole),
            scale,
            self.largest,
        );
        Some(Capture {
            source,
            size: (whole.width, whole.height),
            region,
            width,
            height,
            format: stream::choose(
                &self.encodable,
                self.seats.values().filter_map(Seat::viewing),
            ),
        })
    }

    fn publish(&mut self) {
        self.dirty = false;
        if self.capture.is_none() {
            self.resizing = None;
        }
        let shown = self.source.and_then(|source| {
            let (width, height, _) = self.sources.size(source)?;
            Some((source, (width, height)))
        });
        let (width, height) = self
            .resizing
            .or_else(|| shown.map(|(_, size)| size))
            .unwrap_or_default();
        let control = self.control.as_deref();
        let mut copied = self
            .copied
            .take()
            .filter(|_| control.is_some_and(|control| self.seats.contains_key(control)));
        let shape = self.pointer.and_then(|at| self.shapes.get(at.shape));
        for (viewer, seat) in self.seats.iter_mut().filter(|(_, seat)| seat.watching) {
            seat.mailbox.put(
                State {
                    sources: (!std::mem::replace(&mut seat.has_sources, true))
                        .then(|| self.sources.clone()),
                    source: shown.map(|(source, _)| source),
                    width,
                    height,
                    pointer: self.pointer,
                    shapes: Vec::new(),
                    access: self.access,
                    away: self.away,
                    control: control == Some(viewer.as_str()),
                    copied: if control == Some(viewer.as_str()) {
                        copied.take()
                    } else {
                        None
                    },
                },
                shape,
            );
        }
    }
}

fn command_as_control(input: Input) -> Input {
    const CONTROL_KEY_CODE: u32 = 0x11;
    let swap = |modifiers: u8| {
        if modifiers & META == 0 {
            modifiers
        } else {
            (modifiers & !META) | CONTROL
        }
    };
    match input {
        Input::Key {
            action,
            key,
            code,
            text,
            key_code,
            modifiers,
        } => {
            let (key, code, key_code) = match code.as_str() {
                "MetaLeft" => (
                    "Control".to_owned(),
                    "ControlLeft".to_owned(),
                    CONTROL_KEY_CODE,
                ),
                "MetaRight" => (
                    "Control".to_owned(),
                    "ControlRight".to_owned(),
                    CONTROL_KEY_CODE,
                ),
                _ => (key, code, key_code),
            };
            Input::Key {
                action,
                key,
                code,
                text,
                key_code,
                modifiers: swap(modifiers),
            }
        }
        Input::Mouse {
            action,
            x,
            y,
            button,
            clicks,
            delta_x,
            delta_y,
            modifiers,
        } => Input::Mouse {
            action,
            x,
            y,
            button,
            clicks,
            delta_x,
            delta_y,
            modifiers: swap(modifiers),
        },
        text @ Input::Text { .. } => text,
    }
}

fn reshaped(before: Option<Capture>, after: Option<Capture>) -> bool {
    let pixels = |capture: Capture| (capture.width, capture.height);
    before.zip(after).is_some_and(|(before, after)| {
        before.source == after.source
            && before.size != after.size
            && pixels(before) != pixels(after)
    })
}

fn queued(seats: &HashMap<String, Seat>, viewer: &str) -> usize {
    seats
        .get(viewer)
        .map_or(0, |seat| seat.mailbox.pictures.queued())
}

fn capture_size(
    view: Size,
    looked: Region,
    captured: Region,
    pixels_per_point: f64,
    largest: (f64, f64),
) -> (u32, u32) {
    let shown = (
        f64::from(view.width) * f64::from(view.scale),
        f64::from(view.height) * f64::from(view.scale),
    );
    let (long, short) = if captured.width >= captured.height {
        (captured.width, captured.height)
    } else {
        (captured.height, captured.width)
    };
    let fit = (shown.0 / looked.width)
        .min(shown.1 / looked.height)
        .min(pixels_per_point)
        .min(largest.0 / long)
        .min(largest.1 / short);
    (even(captured.width * fit), even(captured.height * fit))
}

fn even(pixels: f64) -> u32 {
    ((pixels / 2.0).round().max(1.0) as u32) * 2
}

#[cfg(test)]
mod tests {
    use stream::viewer::{Frame, Input, KeyAction, MouseAction, MouseButton};
    use tokio::io::DuplexStream;

    use super::*;
    use crate::link::Display;

    const HEVC: Decoder = Decoder {
        codec: Codec::Hevc,
        hardware: true,
    };

    struct Computer {
        helper: DuplexStream,
        events: mpsc::Sender<Event>,
        owner: watch::Sender<Option<String>>,
        viewers: Vec<Arc<Mailbox>>,
    }

    impl Computer {
        async fn start() -> Self {
            Self::serving(None).await
        }

        async fn serving(owner: Option<&str>) -> Self {
            Self::with(
                owner,
                Access {
                    screen: true,
                    input: true,
                },
            )
            .await
        }

        async fn with(owner: Option<&str>, access: Access) -> Self {
            let (host, mut helper) = tokio::io::duplex(1 << 20);
            let (reader, writer) = tokio::io::split(host);
            let started = Started {
                reader: Box::new(reader),
                writer: Box::new(writer),
                child: None,
                showing: None,
                encodable: vec![Codec::H264, Codec::Hevc],
                largest: (4096, 2304),
                access,
                away: None,
            };
            let calls = Calls {
                notice: Arc::new(|names| Notice {
                    watching: names.join(", "),
                    stop: "Stop".to_owned(),
                }),
                stopped: Arc::new(|| {}),
                problem: Arc::new(|_| {}),
            };
            let owner = owner.map(str::to_owned);
            let (owners, watching) = watch::channel(owner.clone());
            let (live, reader) = Live::new(started, Wanted::Screen, calls, owner, watching);
            let (events, receiver) = mpsc::channel(16);
            tokio::spawn(live.run(reader, receiver));
            let display = Display {
                id: 1,
                width: 1512.0,
                height: 982.0,
                scale: 2.0,
            };
            let sources = Sources {
                displays: vec![display],
                windows: Vec::new(),
            };
            helper
                .write_all(&link::json(&FromHelper::Sources { sources }))
                .await
                .unwrap();
            Self {
                helper,
                events,
                owner: owners,
                viewers: Vec::new(),
            }
        }

        async fn renews(&self) -> bool {
            let (reply, renews) = oneshot::channel();
            self.events.send(Event::Renew(reply)).await.unwrap();
            renews.await.unwrap()
        }

        async fn watch(
            &mut self,
            id: &str,
            size: Size,
            decoders: Vec<Decoder>,
            opened: bool,
        ) -> Arc<Mailbox> {
            let (open, _closed) = oneshot::channel();
            let viewer = Viewer {
                id: id.to_owned(),
                person: "ana".to_owned(),
                name: "Ana".to_owned(),
                local: false,
            };
            let mailbox = Arc::new(Mailbox::default());
            self.viewers.push(Arc::clone(&mailbox));
            self.events
                .send(Event::Join {
                    viewer,
                    seat: 1,
                    open,
                    mailbox: Arc::clone(&mailbox),
                })
                .await
                .unwrap();
            self.say(
                id,
                ToScreen::Watch {
                    size,
                    decoders,
                    anchors: false,
                    opened,
                    command_key: false,
                },
            )
            .await;
            mailbox
        }

        async fn tell(&mut self, said: FromHelper) {
            self.helper.write_all(&link::json(&said)).await.unwrap();
        }

        async fn picture(&mut self, index: usize) -> Frame {
            let mailbox = &self.viewers[index];
            loop {
                if let Some(bytes) = mailbox.pictures.take() {
                    return Frame::decode(&bytes).unwrap();
                }
                mailbox.ready.notified().await;
            }
        }

        async fn leave(&self, viewer: &str) {
            self.events
                .send(Event::Leave {
                    viewer: viewer.to_owned(),
                    seat: 1,
                })
                .await
                .unwrap();
        }

        async fn say(&self, viewer: &str, message: ToScreen) {
            self.events
                .send(Event::Message {
                    viewer: viewer.to_owned(),
                    seat: 1,
                    message,
                })
                .await
                .unwrap();
        }

        async fn next<T>(&mut self, mut wanted: impl FnMut(ToHelper) -> Option<T>) -> T {
            loop {
                let heard = link::read::<ToHelper>(&mut self.helper).await.unwrap();
                if let Some(Message::Said(said)) = heard
                    && let Some(found) = wanted(said)
                {
                    return found;
                }
            }
        }

        async fn generation(&mut self) -> u64 {
            self.next(|said| match said {
                ToHelper::Capture { generation, .. } => Some(generation),
                _ => None,
            })
            .await
        }

        async fn key(&mut self, generation: u64, data: &'static [u8]) {
            let frame = link::frame(
                generation,
                &Encoded {
                    codec: Codec::Hevc,
                    kind: FrameKind::Key,
                    mark: None,
                    region: None,
                    data: Bytes::from_static(data),
                },
            );
            self.helper.write_all(&frame).await.unwrap();
        }

        async fn capture(&mut self) -> (u32, u32, Codec) {
            self.next(|said| match said {
                ToHelper::Capture {
                    width,
                    height,
                    format,
                    ..
                } => Some((width, height, format.codec)),
                _ => None,
            })
            .await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_helper_that_may_not_record_ends_for_a_newer_answer_only_while_no_question_waits() {
        let mut computer = Computer::with(
            None,
            Access {
                screen: false,
                input: false,
            },
        )
        .await;
        tokio::time::advance(ASK_SETTLES).await;

        let (reply, waits) = oneshot::channel();
        computer.events.send(Event::Ask(reply)).await.unwrap();
        assert!(waits.await.unwrap());
        computer
            .next(|said| matches!(said, ToHelper::Ask).then_some(()))
            .await;
        assert!(!computer.renews().await);

        tokio::time::advance(ASK_SETTLES).await;
        assert!(computer.renews().await);
        computer
            .next(|said| matches!(said, ToHelper::Quit).then_some(()))
            .await;
    }

    #[tokio::test]
    async fn another_account_that_signs_in_ends_the_screen_of_the_last_one() {
        let mut computer = Computer::serving(Some("maya")).await;
        computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        computer.capture().await;
        computer.owner.send_replace(Some("ana".to_owned()));
        computer
            .next(|said| matches!(said, ToHelper::Quit).then_some(()))
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn controller_rate_cuts_reach_screen_capture_without_a_tick() {
        let mut computer = Computer::start().await;
        computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        computer.capture().await;
        for bitrate in [6_000_000, 2_000_000] {
            computer.say("phone", ToScreen::Rate { bitrate }).await;
        }
        computer
            .say(
                "phone",
                ToScreen::Clipboard {
                    text: "done".to_owned(),
                },
            )
            .await;
        let mut rates = Vec::new();
        computer
            .next(|said| match said {
                ToHelper::Bitrate { bitrate } => {
                    rates.push(bitrate);
                    None
                }
                ToHelper::Clipboard { .. } => Some(()),
                _ => None,
            })
            .await;
        assert_eq!(rates, [6_000_000, 2_000_000]);
    }

    #[tokio::test(start_paused = true)]
    async fn simultaneous_viewers_share_the_first_picture_on_startup() {
        let mut computer = Computer::start().await;
        computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        computer.capture().await;
        for name in ["tablet", "laptop"] {
            computer
                .watch(name, view(390, 844, 3.0), vec![HEVC], false)
                .await;
        }
        computer
            .say(
                "phone",
                ToScreen::Clipboard {
                    text: "ready".to_owned(),
                },
            )
            .await;
        let key_requested = computer
            .next(|said| match said {
                ToHelper::Keyframe => Some(true),
                ToHelper::Clipboard { .. } => Some(false),
                _ => None,
            })
            .await;
        assert!(!key_requested);
    }

    #[tokio::test]
    async fn choosing_a_watched_screen_again_keeps_the_next_delta() {
        let mut computer = Computer::start().await;
        let size = view(390, 844, 3.0);
        computer.watch("phone", size, vec![HEVC], true).await;
        let generation = computer.generation().await;
        let encoded = |kind| {
            link::frame(
                generation,
                &Encoded {
                    codec: Codec::Hevc,
                    kind,
                    mark: None,
                    region: None,
                    data: Bytes::from_static(b"picture"),
                },
            )
        };
        computer
            .helper
            .write_all(&encoded(FrameKind::Key))
            .await
            .unwrap();
        assert_eq!(computer.picture(0).await.kind, FrameKind::Key);
        computer
            .say(
                "phone",
                ToScreen::Watch {
                    size,
                    decoders: vec![HEVC],
                    anchors: false,
                    opened: true,
                    command_key: false,
                },
            )
            .await;
        // A request on the same event queue is a barrier for the second watch.
        let _ = computer.renews().await;
        for kind in [FrameKind::Delta, FrameKind::Key] {
            computer.helper.write_all(&encoded(kind)).await.unwrap();
        }
        assert_eq!(computer.picture(0).await.kind, FrameKind::Delta);
    }

    #[tokio::test]
    async fn the_capture_follows_the_view_that_acts_last_and_its_input_reaches_the_computer() {
        let mut computer = Computer::start().await;
        computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        assert_eq!(computer.capture().await, (1170, 760, Codec::Hevc));

        computer
            .watch("laptop", view(1440, 900, 2.0), Vec::new(), false)
            .await;
        assert_eq!(computer.capture().await, (1170, 760, Codec::H264));

        let click = Input::Mouse {
            action: MouseAction::Press,
            x: 10.0,
            y: 20.0,
            button: MouseButton::Left,
            clicks: 1,
            delta_x: 0.0,
            delta_y: 0.0,
            modifiers: 0,
        };
        computer
            .say(
                "laptop",
                ToScreen::Input {
                    input: click.clone(),
                },
            )
            .await;
        assert_eq!(computer.capture().await, (2772, 1800, Codec::H264));
        let input = computer
            .next(|said| match said {
                ToHelper::Input { input } => Some(input),
                _ => None,
            })
            .await;
        assert_eq!(input, click);
    }

    #[tokio::test(start_paused = true)]
    async fn slow_and_late_viewers_get_only_the_active_cursor_and_can_return_to_an_old_one() {
        async fn cursor(mailbox: &Mailbox, id: u64) -> State {
            loop {
                if let Some(Update::State(state)) = mailbox.take()
                    && state.pointer.is_some_and(|at| at.shape == id)
                {
                    return state;
                }
                mailbox.ready.notified().await;
            }
        }

        let mut computer = Computer::start().await;
        let size = view(400, 800, 2.0);
        let fast = computer.watch("laptop", size, vec![HEVC], true).await;
        let phone = computer.watch("phone", size, vec![HEVC], false).await;
        let generation = computer.generation().await;
        let image = |id| FromHelper::Shape {
            shape: Shape {
                id,
                png: id.to_string(),
                x: 0.,
                y: 0.,
                width: 12.,
                height: 24.,
            },
        };
        let point = |shape| FromHelper::Pointer {
            generation,
            pointer: Some(Pointer {
                x: 10.,
                y: 20.,
                shape,
            }),
        };
        for id in 1..=300 {
            computer.tell(image(id)).await;
            computer.tell(point(id)).await;
        }
        // Leave the phone's mailbox unread for the whole burst.
        cursor(&fast, 300).await;
        let state = cursor(&phone, 300).await;
        assert_eq!(state.shapes.len(), 1);
        assert_eq!(state.shapes[0].id, 300);

        let late = computer.watch("tablet", size, vec![HEVC], false).await;
        let state = cursor(&late, 300).await;
        assert_eq!(state.shapes.len(), 1);
        assert_eq!(state.shapes[0].id, 300);

        // 299 reached the host but was never delivered to either viewer.
        computer.tell(point(299)).await;
        for viewer in [&phone, &late] {
            let state = cursor(viewer, 299).await;
            assert_eq!(state.shapes.len(), 1);
            assert_eq!(state.shapes[0].id, 299);
        }
        computer.tell(image(1)).await;
        computer.tell(point(1)).await;
        assert_eq!(cursor(&phone, 1).await.shapes[0].id, 1);
    }

    #[test]
    fn motion_is_latest_only_but_never_displaces_a_pending_screen_change() {
        let mailbox = Mailbox::default();
        let pointer = Some(Pointer {
            x: 12.,
            y: 24.,
            shape: 7,
        });
        mailbox.motion(pointer);
        mailbox.put(
            State {
                copied: Some("keep".into()),
                control: true,
                ..State::default()
            },
            None,
        );
        mailbox.motion(pointer);
        let Some(Update::State(state)) = mailbox.take() else {
            panic!("lost screen state")
        };
        assert!(state.control);
        assert_eq!(state.copied.as_deref(), Some("keep"));
        assert_eq!(state.pointer, pointer);
        mailbox.motion(None);
        mailbox.motion(pointer);
        assert_eq!(mailbox.take(), Some(Update::Motion { pointer }));
        mailbox.motion(None);
        let hidden = mailbox.take().unwrap();
        assert_eq!(serde_json::to_string(&hidden).unwrap(), r#"{"move":null}"#);
        assert!(mailbox.take().is_none());
    }

    #[test]
    fn a_slow_viewer_keeps_copied_text_only_while_controlling_the_same_screen() {
        let state = State {
            control: true,
            source: Some(Source::Display { id: 1 }),
            access: Access {
                screen: true,
                input: true,
            },
            ..State::default()
        };
        for (index, next) in [
            state.clone(),
            State {
                control: false,
                ..state.clone()
            },
            State {
                away: Some(Away::Locked),
                ..state.clone()
            },
            State {
                access: Access::default(),
                ..state.clone()
            },
            State {
                source: Some(Source::Display { id: 2 }),
                ..state.clone()
            },
        ]
        .into_iter()
        .enumerate()
        {
            let mailbox = Mailbox::default();
            mailbox.put(
                State {
                    copied: Some("copied".into()),
                    ..state.clone()
                },
                None,
            );
            mailbox.put(next, None);
            let Some(Update::State(view)) = mailbox.take() else {
                panic!("missing state")
            };
            assert_eq!(view.copied.as_deref(), (index == 0).then_some("copied"));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn suspended_capture_ends_pressed_keys_and_ignores_late_clipboard_and_motion() {
        let mut computer = Computer::start().await;
        let mailbox = computer
            .watch("phone", view(400, 800, 2.0), vec![HEVC], true)
            .await;
        let generation = computer.generation().await;
        let key = |action| Input::Key {
            action,
            code: "ShiftLeft".into(),
            key: "Shift".into(),
            key_code: 16,
            text: None,
            modifiers: 0,
        };
        computer
            .say(
                "phone",
                ToScreen::Input {
                    input: key(KeyAction::Down),
                },
            )
            .await;
        let next_action = |said| match said {
            ToHelper::Input { input } => Some(Some(input)),
            ToHelper::Stop => Some(None),
            _ => None,
        };
        assert_eq!(computer.next(next_action).await, Some(key(KeyAction::Down)));
        let pointer = Some(Pointer {
            x: 10.,
            y: 15.,
            shape: 1,
        });
        computer
            .tell(FromHelper::Pointer {
                generation,
                pointer,
            })
            .await;
        computer
            .tell(FromHelper::Away {
                away: Some(Away::Locked),
            })
            .await;
        assert_eq!(computer.next(next_action).await, Some(key(KeyAction::Up)));
        assert_eq!(computer.next(next_action).await, None);
        computer
            .tell(FromHelper::Copied {
                generation,
                text: "stale".into(),
            })
            .await;
        computer
            .tell(FromHelper::Pointer {
                generation,
                pointer,
            })
            .await;
        computer
            .tell(FromHelper::Away {
                away: Some(Away::AnotherAccount),
            })
            .await;
        loop {
            if let Some(Update::State(state)) = mailbox.take()
                && state.away == Some(Away::AnotherAccount)
            {
                assert!(state.pointer.is_none());
                assert!(state.copied.is_none());
                break;
            }
            mailbox.ready.notified().await;
        }
        computer
            .say(
                "phone",
                ToScreen::Input {
                    input: key(KeyAction::Down),
                },
            )
            .await;
        computer
            .say(
                "phone",
                ToScreen::Clipboard {
                    text: "late".into(),
                },
            )
            .await;
        computer.leave("phone").await;
        let clean = computer
            .next(|said| match said {
                ToHelper::Input { .. } | ToHelper::Clipboard { .. } => Some(false),
                ToHelper::Notice { notice: None } => Some(true),
                _ => None,
            })
            .await;
        assert!(clean);
    }

    #[tokio::test(start_paused = true)]
    async fn late_cursor_and_clipboard_from_before_lock_cannot_reach_the_resumed_desktop() {
        let mut computer = Computer::start().await;
        let phone = computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        let retired = computer.generation().await;
        computer
            .tell(FromHelper::Away {
                away: Some(Away::Locked),
            })
            .await;
        computer.tell(FromHelper::Away { away: None }).await;
        let resumed = computer.generation().await;
        assert_ne!(retired, resumed);
        let pointer = Some(Pointer {
            x: 123.,
            y: 12.,
            shape: 1,
        });
        computer
            .tell(FromHelper::Pointer {
                generation: retired,
                pointer,
            })
            .await;
        computer
            .tell(FromHelper::Copied {
                generation: retired,
                text: "retired".into(),
            })
            .await;
        computer
            .tell(FromHelper::Access {
                access: Access {
                    screen: true,
                    input: false,
                },
            })
            .await;
        loop {
            if let Some(Update::State(state)) = phone.take() {
                assert!(state.copied.is_none());
                assert!(state.pointer.is_none());
                if state.access.screen && !state.access.input {
                    break;
                }
            }
            phone.ready.notified().await;
        }
        computer
            .tell(FromHelper::Pointer {
                generation: resumed,
                pointer,
            })
            .await;
        computer
            .tell(FromHelper::Copied {
                generation: resumed,
                text: "current".into(),
            })
            .await;
        loop {
            if let Some(Update::State(state)) = phone.take()
                && let Some(text) = state.copied
            {
                assert_eq!(text, "current");
                assert_eq!(state.pointer, pointer);
                break;
            }
            phone.ready.notified().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn text_copied_on_the_computer_goes_only_to_the_viewer_in_control() {
        let mut computer = Computer::start().await;
        let phone = computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        let generation = computer.generation().await;
        let laptop = computer
            .watch("laptop", view(1440, 900, 2.0), Vec::new(), false)
            .await;
        assert!(!computer.renews().await);
        computer
            .tell(FromHelper::Copied {
                generation,
                text: "secret".to_owned(),
            })
            .await;
        let copied = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(Update::State(State {
                    copied: Some(text), ..
                })) = phone.take()
                {
                    break text;
                }
                phone.ready.notified().await;
            }
        })
        .await
        .expect("the controlling viewer received the clipboard");
        assert_eq!(copied, "secret");
        let Some(Update::State(watching)) = laptop.take() else {
            panic!("the other viewer was watching")
        };
        assert!(!watching.control && watching.copied.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_late_error_from_the_retired_capture_does_not_stop_the_replacement() {
        let mut computer = Computer::start().await;
        computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        let old = computer.generation().await;
        computer
            .tell(FromHelper::Away {
                away: Some(Away::Locked),
            })
            .await;
        computer
            .next(|said| matches!(said, ToHelper::Stop).then_some(()))
            .await;
        computer.tell(FromHelper::Away { away: None }).await;
        let current = computer.generation().await;
        let failure = |generation| FromHelper::Failed {
            generation: Some(generation),
            problem: "capture ended".into(),
        };
        computer.tell(failure(old)).await;
        computer.key(current, b"current").await;
        let frame = tokio::time::timeout(Duration::from_millis(500), computer.picture(0))
            .await
            .unwrap();
        assert_eq!(frame.data.as_ref(), b"current");
        computer.tell(failure(current)).await;
        assert_ne!(computer.generation().await, current);
    }

    #[tokio::test(start_paused = true)]
    async fn locking_retires_unread_pictures_and_drops_pre_lock_frames_even_after_unlock() {
        let mut computer = Computer::start().await;
        let view = view(390, 844, 3.0);
        computer.watch("phone", view, vec![HEVC], true).await;
        let old = computer.generation().await;
        computer.key(old, b"unread").await;
        computer
            .tell(FromHelper::Away {
                away: Some(Away::Locked),
            })
            .await;
        computer
            .next(|said| matches!(said, ToHelper::Stop).then_some(()))
            .await;
        computer.key(old, b"late").await;
        computer.watch("tablet", view, vec![HEVC], false).await;
        computer.tell(FromHelper::Away { away: None }).await;
        let new = computer.generation().await;
        assert_ne!(old, new);
        computer.key(old, b"before lock").await;
        computer.key(new, b"new").await;
        for index in 0..computer.viewers.len() {
            assert_eq!(computer.picture(index).await.data.as_ref(), b"new");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn refreshing_access_keeps_the_chosen_window_when_its_list_returns() {
        let mut computer = Computer::start().await;
        let mailbox = computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        computer.generation().await;
        let sources = Sources {
            displays: vec![Display {
                id: 1,
                width: 1512.0,
                height: 982.0,
                scale: 2.0,
            }],
            windows: vec![crate::link::Window {
                id: 32,
                app: "Editor".into(),
                title: "Note".into(),
                width: 700.0,
                height: 500.0,
                scale: 2.0,
            }],
        };
        computer
            .tell(FromHelper::Sources {
                sources: sources.clone(),
            })
            .await;
        loop {
            if let Some(Update::State(State {
                sources: Some(seen),
                ..
            })) = mailbox.take()
                && !seen.windows.is_empty()
            {
                break;
            }
            mailbox.ready.notified().await;
        }
        let window = Source::Window { id: 32 };
        computer
            .say("phone", ToScreen::Show { source: window })
            .await;
        let selected = computer.generation().await;
        computer
            .tell(FromHelper::Access {
                access: Access::default(),
            })
            .await;
        computer
            .tell(FromHelper::Sources {
                sources: Sources::default(),
            })
            .await;
        loop {
            if let Some(Update::State(state)) = mailbox.take()
                && state.sources == Some(Sources::default())
            {
                assert!(state.source.is_none());
                assert!(!state.access.screen);
                break;
            }
            mailbox.ready.notified().await;
        }
        computer
            .tell(FromHelper::Access {
                access: Access {
                    screen: true,
                    input: true,
                },
            })
            .await;
        computer.tell(FromHelper::Sources { sources }).await;
        let (current, resumed) = computer
            .next(|message| match message {
                ToHelper::Capture {
                    source, generation, ..
                } => Some((generation, source)),
                _ => None,
            })
            .await;
        assert_ne!(current, selected);
        assert_eq!(resumed, window);
    }

    #[tokio::test(start_paused = true)]
    async fn a_resize_preserves_capture_but_returning_to_the_same_display_does_not() {
        let mut computer = Computer::start().await;
        let mailbox = computer
            .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
            .await;
        let first = computer.generation().await;
        computer
            .say(
                "phone",
                ToScreen::Size {
                    size: view(840, 390, 2.0),
                },
            )
            .await;
        assert_eq!(computer.generation().await, first);

        let displays = [1, 2]
            .into_iter()
            .map(|id| Display {
                id,
                width: 1512.0,
                height: 982.0,
                scale: 2.0,
            })
            .collect();
        computer
            .tell(FromHelper::Sources {
                sources: Sources {
                    displays,
                    windows: Vec::new(),
                },
            })
            .await;
        loop {
            if let Some(Update::State(State {
                sources: Some(sources),
                ..
            })) = mailbox.take()
                && sources.displays.len() == 2
            {
                break;
            }
            mailbox.ready.notified().await;
        }
        let display = |id| ToScreen::Show {
            source: Source::Display { id },
        };
        computer.say("phone", display(2)).await;
        let second = computer.generation().await;
        assert_ne!(second, first);
        computer.say("phone", display(1)).await;
        let returned = computer.generation().await;
        assert_ne!(returned, first);
        assert_ne!(returned, second);
        computer.key(first, b"old first").await;
        computer.key(second, b"old second").await;
        computer.key(returned, b"current").await;
        assert_eq!(computer.picture(0).await.data.as_ref(), b"current");
    }

    #[test]
    fn disconnect_releases_each_still_held_key_once_after_repeats_and_partial_chords() {
        let keys = [
            ("Shift", "ShiftLeft", 16),
            ("Shift", "ShiftRight", 16),
            ("a", "KeyA", 65),
        ];
        for lifted in 0..1 << keys.len() {
            let mut pressed = Pressed::default();
            let mut expected = Vec::new();
            for (index, (key, code, key_code)) in keys.iter().enumerate() {
                let event = |action| Input::Key {
                    action,
                    key: key.to_string(),
                    code: code.to_string(),
                    key_code: *key_code,
                    text: None,
                    modifiers: 0,
                };
                pressed.accept(&event(KeyAction::Down));
                pressed.accept(&event(KeyAction::Down));
                if lifted & (1 << index) != 0 {
                    pressed.accept(&event(KeyAction::Up));
                } else {
                    expected.push(event(KeyAction::Up));
                }
            }
            expected.reverse();
            assert_eq!(pressed.released().collect::<Vec<_>>(), expected);
        }
    }

    #[tokio::test]
    async fn a_replaced_screen_pipe_cannot_send_late_clipboard_or_input_messages() {
        let mut computer = Computer::start().await;
        computer
            .watch("phone", view(800, 600, 1.0), Vec::new(), true)
            .await;
        for message in [
            ToScreen::Clipboard {
                text: "stale".to_owned(),
            },
            ToScreen::Input {
                input: Input::Text {
                    text: "stale".to_owned(),
                },
            },
        ] {
            computer
                .events
                .send(Event::Message {
                    viewer: "phone".into(),
                    seat: 0,
                    message,
                })
                .await
                .unwrap();
        }
        computer
            .say(
                "phone",
                ToScreen::Clipboard {
                    text: "current".to_owned(),
                },
            )
            .await;
        let text = computer
            .next(|said| match said {
                ToHelper::Clipboard { text }
                | ToHelper::Input {
                    input: Input::Text { text },
                } => Some(text),
                _ => None,
            })
            .await;
        assert_eq!(text, "current");
    }

    #[tokio::test]
    async fn queued_hover_keeps_the_last_position_before_each_click_and_every_drag() {
        let mouse = |action, button, x| ToHelper::Input {
            input: Input::Mouse {
                action,
                button,
                x,
                y: 10.0,
                clicks: 1,
                delta_x: 0.0,
                delta_y: 0.0,
                modifiers: 0,
            },
        };
        let (send, queue) = mpsc::channel(8);
        let (mut helper, writer) = tokio::io::duplex(4096);
        let commands = [
            mouse(MouseAction::Move, MouseButton::None, 1.0),
            mouse(MouseAction::Move, MouseButton::None, 2.0),
            mouse(MouseAction::Press, MouseButton::Left, 2.0),
            mouse(MouseAction::Move, MouseButton::None, 3.0),
            mouse(MouseAction::Move, MouseButton::None, 4.0),
            mouse(MouseAction::Release, MouseButton::Left, 4.0),
        ];
        for command in &commands {
            send.try_send(command.clone()).unwrap();
        }
        drop(send);
        write_commands(Box::new(writer), queue).await;
        for expected in &commands[1..] {
            let Some(Message::Said(actual)) = link::read::<ToHelper>(&mut helper).await.unwrap()
            else {
                panic!("missing input")
            };
            assert_eq!(expected, &actual);
        }
        assert!(link::read::<ToHelper>(&mut helper).await.unwrap().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn opening_another_view_keeps_the_chord_until_its_controller_leaves() {
        let mut computer = Computer::start().await;
        let size = view(400, 800, 2.0);
        computer.watch("phone", size, vec![HEVC], true).await;
        computer.generation().await;
        let key = |action| Input::Key {
            action,
            key: "Shift".into(),
            code: "ShiftLeft".into(),
            text: None,
            key_code: 16,
            modifiers: 0,
        };
        computer
            .say(
                "phone",
                ToScreen::Input {
                    input: key(KeyAction::Down),
                },
            )
            .await;
        computer.watch("tablet", size, vec![HEVC], true).await;
        let marker = "same controller".to_owned();
        computer
            .say(
                "phone",
                ToScreen::Clipboard {
                    text: marker.clone(),
                },
            )
            .await;
        computer.leave("phone").await;
        computer
            .say(
                "tablet",
                ToScreen::Input {
                    input: key(KeyAction::Up),
                },
            )
            .await;
        let done = Input::Text {
            text: "done".into(),
        };
        computer
            .say(
                "tablet",
                ToScreen::Input {
                    input: done.clone(),
                },
            )
            .await;
        let take = |said| match said {
            ToHelper::Input { .. } | ToHelper::Clipboard { .. } => Some(said),
            _ => None,
        };
        assert_eq!(
            computer.next(take).await,
            ToHelper::Input {
                input: key(KeyAction::Down)
            }
        );
        assert_eq!(
            computer.next(take).await,
            ToHelper::Clipboard { text: marker }
        );
        assert_eq!(
            computer.next(take).await,
            ToHelper::Input {
                input: key(KeyAction::Up)
            }
        );
        assert_eq!(computer.next(take).await, ToHelper::Input { input: done });
    }

    fn mouse(action: MouseAction, button: MouseButton, x: f64) -> Input {
        Input::Mouse {
            action,
            button,
            x,
            y: 20.,
            clicks: 1,
            delta_x: 0.,
            delta_y: 0.,
            modifiers: 0,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_delayed_viewport_update_cannot_end_another_viewers_drag() {
        let mut computer = Computer::start().await;
        let size = view(400, 800, 2.0);
        computer.watch("phone", size, vec![HEVC], true).await;
        computer.generation().await;
        computer.watch("tablet", size, vec![HEVC], false).await;
        let look = |claim: bool| {
            serde_json::from_value::<ToScreen>(serde_json::json!({
            "type": "look", "source": { "kind": "display", "id": 1 }, "region": null, "claim": claim
        })).unwrap()
        };
        let left = MouseButton::Left;
        let press = mouse(MouseAction::Press, left, 10.);
        let moved = mouse(MouseAction::Move, left, 20.);
        let end = Input::Text {
            text: "done".into(),
        };
        for (viewer, message) in [
            (
                "phone",
                ToScreen::Input {
                    input: press.clone(),
                },
            ),
            ("tablet", look(false)),
            (
                "phone",
                ToScreen::Input {
                    input: moved.clone(),
                },
            ),
            ("tablet", look(true)),
            (
                "phone",
                ToScreen::Input {
                    input: mouse(MouseAction::Release, left, 30.),
                },
            ),
            ("tablet", ToScreen::Input { input: end.clone() }),
        ] {
            computer.say(viewer, message).await;
        }
        for expected in [press, moved, mouse(MouseAction::Release, left, 20.), end] {
            let actual = computer
                .next(|said| match said {
                    ToHelper::Input { input } => Some(input),
                    _ => None,
                })
                .await;
            assert_eq!(actual, expected);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn control_handoff_ends_the_old_drag_before_input_and_discards_late_releases() {
        let mut computer = Computer::start().await;
        let size = view(400, 800, 2.0);
        computer.watch("phone", size, vec![HEVC], true).await;
        computer.generation().await;
        computer.watch("tablet", size, vec![HEVC], false).await;
        let key = |action| Input::Key {
            action,
            key: "Shift".into(),
            code: "ShiftLeft".into(),
            text: None,
            key_code: 16,
            modifiers: 0,
        };
        let left = MouseButton::Left;
        let end = Input::Text {
            text: "done".into(),
        };
        for (id, input) in [
            ("phone", key(KeyAction::Down)),
            ("phone", mouse(MouseAction::Press, left, 11.)),
            ("tablet", mouse(MouseAction::Move, MouseButton::None, 99.)),
            ("tablet", key(KeyAction::Down)),
            ("tablet", mouse(MouseAction::Press, left, 22.)),
            ("phone", mouse(MouseAction::Move, left, 50.)),
            ("phone", mouse(MouseAction::Release, left, 50.)),
            ("phone", key(KeyAction::Up)),
            ("tablet", mouse(MouseAction::Release, left, 23.)),
            ("tablet", key(KeyAction::Up)),
            ("tablet", end.clone()),
        ] {
            computer.say(id, ToScreen::Input { input }).await;
        }
        let mut played = Vec::new();
        loop {
            let input = computer
                .next(|said| match said {
                    ToHelper::Input { input } => Some(input),
                    _ => None,
                })
                .await;
            if input == end {
                break;
            }
            played.push(input);
        }
        assert_eq!(
            played,
            [
                key(KeyAction::Down),
                mouse(MouseAction::Press, left, 11.),
                mouse(MouseAction::Release, left, 11.),
                key(KeyAction::Up),
                key(KeyAction::Down),
                mouse(MouseAction::Press, left, 22.),
                mouse(MouseAction::Release, left, 23.),
                key(KeyAction::Up),
            ]
        );
    }

    #[tokio::test]
    async fn a_viewer_that_goes_while_holding_a_button_and_a_key_lets_go_of_both() {
        let mut computer = Computer::start().await;
        computer
            .watch("laptop", view(1440, 900, 2.0), Vec::new(), true)
            .await;
        let command = Input::Key {
            action: KeyAction::Down,
            key: "Meta".to_owned(),
            code: "MetaLeft".to_owned(),
            text: None,
            key_code: 91,
            modifiers: 4,
        };
        let press = Input::Mouse {
            action: MouseAction::Press,
            x: 10.0,
            y: 20.0,
            button: MouseButton::Left,
            clicks: 1,
            delta_x: 0.0,
            delta_y: 0.0,
            modifiers: 4,
        };
        for input in [command, press] {
            computer.say("laptop", ToScreen::Input { input }).await;
        }
        computer.leave("laptop").await;
        let mut played = Vec::new();
        while played.len() < 4 {
            played.push(
                computer
                    .next(|said| match said {
                        ToHelper::Input { input } => Some(input),
                        _ => None,
                    })
                    .await,
            );
        }
        assert_eq!(
            played[2..],
            [
                Input::Mouse {
                    action: MouseAction::Release,
                    x: 10.0,
                    y: 20.0,
                    button: MouseButton::Left,
                    clicks: 1,
                    delta_x: 0.0,
                    delta_y: 0.0,
                    modifiers: 0,
                },
                Input::Key {
                    action: KeyAction::Up,
                    key: "Meta".to_owned(),
                    code: "MetaLeft".to_owned(),
                    text: None,
                    key_code: 91,
                    modifiers: 0,
                },
            ]
        );
    }

    fn view(width: u32, height: u32, scale: f32) -> Size {
        Size {
            width,
            height,
            scale,
        }
    }
}
