use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use objc2_application_services::{
    AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CGPoint};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use screen::link::{self, Access, Away, FromHelper, Message, Source, Sources, ToHelper, VERSION};
use stream::viewer::{Input, MouseAction};
use stream_encode::{Encoder, Settings};
use tokio::{io::AsyncWriteExt as _, sync::mpsc};

use super::{
    app,
    capture::{Capture, Frames, Wanted},
    clipboard::{self, Clipboard},
    hand,
    input::Hands,
    power::{self, Power},
    raise,
    sources::{self, Content},
};
use crate::common::lets_go;

pub(super) const MESSAGES: usize = 64;
const LOOK_EVERY: Duration = Duration::from_secs(2);
const RAISING: Duration = Duration::from_millis(50);
const COPIES_EVERY: Duration = Duration::from_millis(500);

pub(super) enum Event {
    Stopped,
    Failed(String),
    Copied(String),
    Changed,
}

pub(super) fn print_access() {
    use std::io::Write as _;

    let current = access();
    drop(writeln!(
        std::io::stdout().lock(),
        "{{\"screen\":{},\"input\":{}}}",
        current.screen,
        current.input
    ));
}

pub(super) fn serve(
    token: String,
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
        let mut session = Session::new(say, events);
        session.hello(token).await;
        session.run(hearing).await;
    });
}

async fn write(mut saying: mpsc::Receiver<Bytes>) {
    let mut output = tokio::io::stdout();
    while let Some(message) = saying.recv().await {
        if output.write_all(&message).await.is_err() || output.flush().await.is_err() {
            return;
        }
    }
}

async fn read(heard: mpsc::Sender<ToHelper>) {
    let mut input = tokio::io::stdin();
    while let Ok(Some(message)) = link::read::<ToHelper>(&mut input).await {
        if let Message::Said(said) = message
            && heard.send(said).await.is_err()
        {
            return;
        }
    }
}

struct Session {
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<Event>,
    access: Access,
    away: Option<Away>,
    slept: bool,
    watched: bool,
    power: Power,
    content: Option<Content>,
    sources: Sources,
    capture: Option<Capture>,
    frames: Option<Arc<Frames>>,
    hands: Hands,
    clipboard: Clipboard,
}

impl Session {
    fn new(say: mpsc::Sender<Bytes>, events: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            say,
            events,
            access: Access::default(),
            away: None,
            slept: false,
            watched: false,
            power: Power::default(),
            content: None,
            sources: Sources::default(),
            capture: None,
            frames: None,
            hands: Hands::new(),
            clipboard: Clipboard::new(),
        }
    }

    async fn hello(&mut self, token: String) {
        self.access = access();
        self.away = self.away_now();
        self.tell(FromHelper::Hello {
            token,
            version: VERSION,
            encodable: Encoder::encodable(),
            largest: Encoder::largest(),
            access: self.access,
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
        let mut copies = tokio::time::interval(COPIES_EVERY);
        copies.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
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
                Some(event) = events.recv() => self.event(event).await,
                _ = looking.tick() => self.look().await,
                _ = copies.tick(), if self.capture.is_some() => self.copies(),
            }
        }
        self.stop().await;
    }

    async fn hear(&mut self, said: ToHelper) -> bool {
        match said {
            ToHelper::Capture {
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
                if let Err(problem) = self.capture(wanted, settings).await {
                    self.fail(problem).await;
                }
            }
            ToHelper::Stop => self.stop().await,
            ToHelper::Keyframe => self.encoder(Encoder::want_key),
            ToHelper::Recover => self.encoder(Encoder::recover),
            ToHelper::Held { marks } => self.encoder(|encoder| encoder.held(&marks)),
            ToHelper::Bitrate { bitrate } => self.encoder(|encoder| encoder.set_bitrate(bitrate)),
            ToHelper::Pace { pace } => self.encoder(|encoder| encoder.set_pace(pace)),
            ToHelper::Input { input } => self.play(&input).await,
            ToHelper::Notice { notice } => {
                let first = notice.is_some() && !self.watched;
                self.watched = notice.is_some();
                app::notice(notice);
                if first {
                    self.slept = false;
                    self.look().await;
                }
            }
            ToHelper::Clipboard { text } => self.clipboard.put(&text),
            ToHelper::Ask => {
                if !self.access.screen {
                    CGRequestScreenCaptureAccess();
                } else if !self.access.input {
                    ask_control();
                }
            }
            ToHelper::Look => {
                let access = access();
                if access != self.access {
                    self.access = access;
                    if self.capture.is_some() {
                        app::listen(access.input);
                    }
                }
                self.tell(FromHelper::Access { access }).await;
            }
            ToHelper::Quit => return false,
        }
        true
    }

    async fn capture(&mut self, wanted: Wanted, settings: Settings) -> Result<(), String> {
        if !self.access.screen {
            return Err("Kodosi Screen may not record the screen".to_owned());
        }
        let content = self
            .content
            .as_ref()
            .ok_or("Kodosi Screen has not listed the screens yet")?;
        let frames = if let Some(frames) = &self.frames {
            Arc::clone(frames)
        } else {
            let frames = Frames::new(settings, self.say.clone(), self.events.clone());
            self.frames = Some(Arc::clone(&frames));
            frames
        };
        frames.encode_as(settings);
        if let Some(capture) = self
            .capture
            .as_ref()
            .filter(|capture| capture.source == wanted.source)
        {
            return capture.update(content, wanted).await;
        }
        if let Some(earlier) = self.capture.take() {
            earlier.stop().await;
        } else {
            self.clipboard.settle();
        }
        self.capture = Some(Capture::start(content, wanted, frames).await?);
        self.power.keep_awake(true);
        app::follow(Some(wanted.source));
        // Without Accessibility, macOS asks for Input Monitoring when a tap hears keys.
        app::listen(self.access.input);
        Ok(())
    }

    async fn stop(&mut self) {
        app::follow(None);
        app::listen(false);
        self.hands.let_go();
        if let Some(capture) = self.capture.take() {
            capture.stop().await;
        }
        self.power.keep_awake(false);
        self.frames = None;
    }

    async fn fail(&mut self, problem: String) {
        self.stop().await;
        self.tell(FromHelper::Failed { problem }).await;
        self.look().await;
    }

    async fn event(&mut self, event: Event) {
        match event {
            Event::Stopped => {
                self.stop().await;
                app::notice(None);
                self.tell(FromHelper::Stopped).await;
            }
            Event::Failed(problem) => {
                if self.capture.is_some() {
                    self.fail(problem).await;
                }
            }
            Event::Changed => self.look().await,
            Event::Copied(text) => {
                if self.clipboard.is_new(&text) {
                    self.tell(FromHelper::Copied { text }).await;
                }
            }
        }
    }

    fn encoder(&self, work: impl FnOnce(&mut Encoder)) {
        if let Some(frames) = &self.frames {
            frames.encoder(work);
        }
    }

    fn copies(&mut self) {
        if !self.clipboard.changed() {
            return;
        }
        let events = self.events.clone();
        tokio::spawn(async move {
            if let Ok(Some(text)) = tokio::task::spawn_blocking(clipboard::copied).await {
                drop(events.send(Event::Copied(text)));
            }
        });
    }

    async fn play(&mut self, input: &Input) {
        let Some(source) = self.capture.as_ref().map(|capture| capture.source) else {
            return;
        };
        if hand::busy() && !lets_go(input) {
            return;
        }
        let Some(bounds) = sources::bounds(source).filter(|_| self.access.input) else {
            return;
        };
        if let (
            Source::Window { id },
            Input::Mouse {
                action: MouseAction::Press,
                x,
                y,
                ..
            },
        ) = (source, input)
            && raise::raise(id, CGPoint::new(bounds.origin.x + x, bounds.origin.y + y))
        {
            tokio::time::sleep(RAISING).await;
        }
        self.hands.play(input, bounds);
    }

    async fn look(&mut self) {
        self.check_access().await;
        let away = self.away_now();
        if away.is_none()
            && self.access.screen
            && let Ok(content) = Content::now().await
        {
            let sources = content.sources();
            self.content = Some(content);
            if !same(&sources, &self.sources) {
                self.sources = sources.clone();
                self.tell(FromHelper::Sources { sources }).await;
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
            self.power.wake();
        }
        (asleep && slept).then_some(Away::Asleep)
    }

    async fn check_access(&mut self) {
        let access = access();
        if access != self.access {
            self.access = access;
            if self.capture.is_some() {
                app::listen(access.input);
            }
            self.tell(FromHelper::Access { access }).await;
        }
    }

    async fn tell(&self, message: FromHelper) {
        drop(self.say.send(link::json(&message)).await);
    }
}

fn same(sources: &Sources, known: &Sources) -> bool {
    let by_id = |sources: &Sources| {
        let mut windows = sources.windows.clone();
        windows.sort_by_key(|window| window.id);
        windows
    };
    sources.displays == known.displays && by_id(sources) == by_id(known)
}

fn ask_control() {
    // SAFETY: `kAXTrustedCheckOptionPrompt` is a static system constant, and `options` is a valid CFDictionary.
    unsafe {
        let key: &CFString = kAXTrustedCheckOptionPrompt;
        let value = CFBoolean::new(true);
        let options = CFDictionary::from_slices(&[key], &[value]);
        AXIsProcessTrustedWithOptions(Some(options.as_opaque()));
    }
}

fn access() -> Access {
    Access {
        screen: CGPreflightScreenCaptureAccess(),
        // SAFETY: `AXIsProcessTrusted` takes no arguments and queries this process's Accessibility grant.
        input: unsafe { AXIsProcessTrusted() },
    }
}
