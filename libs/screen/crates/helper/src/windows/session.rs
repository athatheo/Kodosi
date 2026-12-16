use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use screen::link::{self, Access, Away, FromHelper, Source, Sources, ToHelper, VERSION, WindowId};
use stream::viewer::Input;
use stream_encode::{Encoder, Settings};
use tokio::sync::mpsc;

use super::{
    app::Window,
    capture::{Capture, Wanted},
    clipboard::{self, Clipboard},
    hand::{self, Listening},
    input::Hands,
    power::{self, Power},
    sources::{self, Screen},
};
use crate::common::{Frames, read, write};

pub(super) const MESSAGES: usize = 64;
const LOOK_EVERY: Duration = Duration::from_secs(2);
const RAISING: Duration = Duration::from_millis(300);

pub(super) enum Event {
    Stopped,
    Failed(u64, String),
    Changed,
    Destroyed(u64),
    ClipboardChanged,
    Copied {
        generation: u64,
        seen: u32,
        text: String,
    },
}

pub(super) fn serve(
    token: String,
    window: Window,
    say: mpsc::Sender<Bytes>,
    saying: mpsc::Receiver<Bytes>,
    events: mpsc::UnboundedSender<Event>,
    hearing: mpsc::UnboundedReceiver<Event>,
) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    runtime.block_on(async move {
        tokio::spawn(write(saying));
        let mut session = Session::new(window, say, events);
        session.hello(token).await;
        session.run(hearing).await;
    });
    // A thread blocked reading the host's link would otherwise keep the helper from exiting.
    runtime.shutdown_timeout(Duration::ZERO);
}

// Where the window is, if this input reaches it. A press brings it in front of the others first.
async fn reach(target: WindowId, input: &Input) -> Option<Screen> {
    let reached = sources::window_input(target, input);
    if reached.is_some() || !input.takes_control() {
        return reached;
    }
    sources::raise(target)?;
    let raised = async {
        loop {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if let Some(screen) = sources::window_input(target, input) {
                return screen;
            }
        }
    };
    let screen = tokio::time::timeout(RAISING, raised).await.ok()?;
    (power::session_away().is_none() && !hand::busy()).then_some(screen)
}

struct Session {
    window: Window,
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<Event>,
    away: Option<Away>,
    slept: bool,
    watched: bool,
    power: Power,
    screens: Vec<Screen>,
    sources: Sources,
    next_window: u32,
    bound: Option<WindowId>,
    writer: Option<u64>,
    capture: Option<Capture>,
    frames: Option<Arc<Frames>>,
    hands: Hands,
    listening: Option<Listening>,
    clipboard: Clipboard,
}

impl Session {
    fn new(window: Window, say: mpsc::Sender<Bytes>, events: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            window,
            say,
            events,
            away: None,
            slept: false,
            watched: false,
            power: Power::default(),
            screens: Vec::new(),
            sources: Sources::default(),
            next_window: 0,
            bound: None,
            writer: None,
            capture: None,
            frames: None,
            hands: Hands::new(),
            listening: None,
            clipboard: Clipboard::new(),
        }
    }

    async fn hello(&mut self, token: String) {
        self.away = self.away_now();
        self.tell(FromHelper::Hello {
            token,
            version: VERSION,
            encodable: Encoder::encodable(),
            largest: Encoder::largest(),
            access: Access {
                screen: true,
                input: true,
            },
            away: self.away,
        })
        .await;
        self.look().await;
    }

    async fn run(&mut self, mut events: mpsc::UnboundedReceiver<Event>) {
        let (heard, mut hearing) = mpsc::channel(MESSAGES);
        tokio::spawn(read(heard));
        let mut looking = tokio::time::interval(LOOK_EVERY);
        looking.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut priority = tokio::time::interval(Duration::from_millis(50));
        priority.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                said = hearing.recv() => {
                    let Some(said) = said else {
                        break;
                    };
                    if !self.hear(said).await {
                        break;
                    }
                }
                Some(event) = events.recv() => {
                    if let Event::Destroyed(native) = event && self.bound.is_some_and(|w| w.native == native) {
                        break;
                    }
                    self.event(event).await;
                }
                _ = looking.tick() => self.look().await,
                _ = priority.tick(), if self.bound.is_some() => {
                    if let Some(target) = self.bound {
                        if sources::handle(target).is_none() { break; }
                        if hand::take_press() && sources::active(target) {
                            self.interrupt(FromHelper::Interrupted).await;
                        }
                    }
                }
            }
        }
        self.stop().await;
        self.window.notice(None);
    }

    async fn hear(&mut self, said: ToHelper) -> bool {
        match said {
            ToHelper::Capture { source, .. }
                if self
                    .bound
                    .is_some_and(|w| source != (Source::Window { id: w.id })) =>
            {
                return false;
            }
            ToHelper::Capture {
                generation,
                source,
                region,
                width,
                height,
                format,
                bitrate,
                pace,
                ..
            } => {
                let wanted = Wanted {
                    source,
                    region,
                    width,
                    height,
                };
                let settings = Settings {
                    format,
                    bitrate,
                    pace,
                };
                if let Err(problem) = self.capture(generation, wanted, settings).await {
                    self.fail(generation, problem).await;
                }
            }
            ToHelper::Stop => self.stop().await,
            ToHelper::Keyframe => self.with_frames(|f| f.lock().encoder.want_key()),
            ToHelper::Recover { marks } => self.with_frames(|f| f.lock().encoder.recover(&marks)),
            ToHelper::Held { marks } => self.with_frames(|f| f.lock().encoder.held(&marks)),
            ToHelper::Bitrate { bitrate } => {
                self.with_frames(|f| f.configure(|s| s.bitrate = bitrate))
            }
            ToHelper::Pace { pace } => self.with_frames(|f| f.configure(|s| s.pace = pace)),
            ToHelper::Input { input } => {
                if self.bound.is_none() {
                    self.play(&input).await;
                }
            }
            ToHelper::Fence {
                serial,
                target,
                writing,
            } => {
                self.hands.let_go();
                if self.bound.is_none() {
                    hand::take_press();
                }
                if target.is_none() {
                    self.listening = None;
                } else if self.listening.is_none() {
                    self.listening = Listening::start();
                }
                let accepted = target.is_none_or(|w| {
                    self.window.tracking
                        && self.listening.is_some()
                        && self.away.is_none()
                        && self.bound.is_none_or(|old| w == old)
                        && sources::handle(w).is_some()
                        && self
                            .sources
                            .windows
                            .iter()
                            .any(|source| source.identity() == w)
                });
                self.bound = target;
                self.writer = (accepted && writing && target.is_some()).then_some(serial);
                self.tell(FromHelper::Fenced { serial, accepted }).await;
                if !accepted {
                    return false;
                }
            }
            ToHelper::WindowInput { serial, input } => {
                if let Some(target) = self.bound
                    && self.writer == Some(serial)
                {
                    if self
                        .capture
                        .as_ref()
                        .is_some_and(|capture| capture.source == (Source::Window { id: target.id }))
                        && power::session_away().is_none()
                        && (!hand::busy() || input.releases())
                        && let Some(screen) = reach(target, &input).await
                    {
                        self.hands.play(&input, &screen);
                    } else if !input.hover() {
                        self.interrupt(FromHelper::Obstructed).await;
                    }
                }
            }
            ToHelper::Notice { notice } => {
                let first = notice.is_some() && !self.watched;
                self.watched = notice.is_some();
                self.window.notice(notice);
                if first {
                    self.slept = false;
                    self.look().await;
                }
            }
            ToHelper::Clipboard { text } => {
                if self.bound.is_none() && self.watched && self.away.is_none() {
                    self.clipboard.put(self.window, &text);
                }
            }
            ToHelper::Ask => {}
            ToHelper::Look => {
                self.tell(FromHelper::Access {
                    access: Access {
                        screen: true,
                        input: true,
                    },
                })
                .await;
            }
            ToHelper::Quit => return false,
        }
        true
    }

    async fn capture(
        &mut self,
        generation: u64,
        wanted: Wanted,
        settings: Settings,
    ) -> Result<(), String> {
        let target = match wanted.source {
            Source::Window { id } => Some(
                self.sources
                    .windows
                    .iter()
                    .find(|w| w.id == id)
                    .ok_or("the window is gone")?
                    .identity(),
            ),
            Source::Display { .. } => None,
        };
        let mut screen = self
            .screens
            .iter()
            .find(|screen| target.is_some() || wanted.source == (Source::Display { id: screen.id }))
            .cloned()
            .ok_or("the display is gone")?;
        if let Some(target) = target {
            let window = self
                .sources
                .windows
                .iter()
                .find(|w| w.identity() == target)
                .ok_or("the window is gone")?;
            screen.scale = window.scale;
        }
        if let (Some(capture), Some(frames)) = (&self.capture, &self.frames)
            && frames.generation == generation
        {
            frames.configure(|current| *current = settings);
            capture.update(wanted);
            return Ok(());
        }
        if let Some(earlier) = self.capture.take() {
            earlier.stop().await;
        } else {
            self.clipboard.settle();
        }
        let frames = Frames::new(
            generation,
            settings,
            self.say.clone(),
            self.events.clone(),
            Event::Failed,
        );
        self.frames = Some(Arc::clone(&frames));
        self.capture = Some(
            Capture::start(
                screen,
                target,
                wanted,
                frames,
                self.say.clone(),
                self.events.clone(),
            )
            .await?,
        );
        self.power.keep_awake(true);
        if self.listening.is_none() {
            self.listening = Listening::start();
        }
        Ok(())
    }

    async fn stop(&mut self) {
        if let Some(capture) = self.capture.take() {
            capture.stop().await;
        }
        self.hands.let_go();
        if self.bound.is_none() {
            self.listening = None;
        }
        self.power.keep_awake(false);
        self.frames = None;
    }

    async fn fail(&mut self, generation: u64, problem: String) {
        self.stop().await;
        self.tell(FromHelper::Failed {
            generation: Some(generation),
            problem,
        })
        .await;
        self.look().await;
    }

    async fn event(&mut self, event: Event) {
        match event {
            Event::Stopped => {
                self.stop().await;
                self.tell(FromHelper::Stopped).await;
            }
            Event::Failed(generation, problem) => {
                if self
                    .frames
                    .as_ref()
                    .is_some_and(|frames| frames.generation == generation)
                {
                    self.fail(generation, problem).await;
                }
            }
            Event::Changed => self.look().await,
            Event::Destroyed(native) => {
                let count = self.sources.windows.len();
                self.sources.windows.retain(|w| w.native != native);
                if self.sources.windows.len() != count {
                    self.tell(FromHelper::Sources {
                        sources: self.sources.clone(),
                    })
                    .await;
                }
            }
            Event::ClipboardChanged => self.copies(),
            Event::Copied {
                generation,
                seen,
                text,
            } => {
                if self.copy_generation() == Some(generation) && seen == self.clipboard.seen() {
                    self.tell(FromHelper::Copied { generation, text }).await;
                }
            }
        }
    }

    fn with_frames(&self, work: impl FnOnce(&Frames)) {
        if let Some(frames) = &self.frames {
            work(frames);
        }
    }

    fn copy_generation(&self) -> Option<u64> {
        if self.bound.is_some() {
            return None;
        }
        self.frames
            .as_ref()
            .filter(|_| self.watched && self.away.is_none() && self.capture.is_some())
            .map(|frames| frames.generation)
    }

    fn copies(&mut self) {
        let Some(generation) = self.copy_generation() else {
            return;
        };
        if !self.clipboard.changed() {
            return;
        }
        let seen = self.clipboard.seen();
        let events = self.events.clone();
        tokio::spawn(async move {
            if let Ok(Some(text)) = tokio::task::spawn_blocking(clipboard::copied).await {
                drop(events.send(Event::Copied {
                    generation,
                    seen,
                    text,
                }));
            }
        });
    }

    async fn interrupt(&mut self, reason: FromHelper) {
        self.hands.let_go();
        self.writer = None;
        self.tell(reason).await;
    }

    async fn play(&mut self, input: &Input) {
        let Some(source) = self.capture.as_ref().map(|capture| capture.source) else {
            return;
        };
        if hand::busy() && !input.releases() {
            return;
        }
        if let Source::Window { id } = source {
            let windows = &self.sources.windows;
            let target = windows.iter().find(|w| w.id == id).map(|w| w.identity());
            let screen = match target {
                Some(target) => reach(target, input).await,
                None => None,
            };
            if let Some(screen) = screen {
                self.hands.play(input, &screen);
            } else {
                self.hands.let_go();
            }
        } else if let Some(screen) = self
            .screens
            .iter()
            .find(|screen| Source::Display { id: screen.id } == source)
        {
            self.hands.play(input, screen);
        }
    }

    async fn look(&mut self) {
        let away = self.away_now();
        if away.is_none() {
            let screens = sources::screens();
            if !screens.is_empty() {
                let sources =
                    sources::sources(&screens, &self.sources.windows, &mut self.next_window);
                self.screens = screens;
                if sources != self.sources {
                    self.sources = sources.clone();
                    self.tell(FromHelper::Sources { sources }).await;
                }
            }
        }
        if away != self.away {
            self.away = away;
            self.tell(FromHelper::Away { away }).await;
        }
    }

    fn away_now(&mut self) -> Option<Away> {
        if let Some(away) = power::session_away() {
            self.slept = false;
            return Some(away);
        }
        let asleep = power::display_asleep();
        let slept = std::mem::replace(&mut self.slept, asleep);
        if asleep && self.watched {
            power::wake();
        }
        (asleep && slept).then_some(Away::Asleep)
    }

    async fn tell(&self, message: FromHelper) {
        drop(self.say.send(link::json(&message)).await);
    }
}
