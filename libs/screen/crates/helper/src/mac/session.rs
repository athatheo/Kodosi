use std::time::Duration;

use bytes::Bytes;
use objc2_application_services::{
    AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CGPoint};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use screen::link::{self, Access, Away, FromHelper, Source, Sources, ToHelper, VERSION};
use stream::viewer::{Input, MouseAction};
use stream_encode::{Encoder, Settings};
use tokio::sync::mpsc;

use super::{
    app,
    capture::{Capture, Wanted},
    clipboard::{self, Clipboard},
    hand,
    input::Hands,
    power::{self, Power},
    raise,
    sources::{self, Content},
};
use crate::common::{Frames, lets_go, read, write};

pub(super) const MESSAGES: usize = 64;
const LOOK_EVERY: Duration = Duration::from_secs(2);
const RAISING: Duration = Duration::from_millis(50);
const COPIES_EVERY: Duration = Duration::from_millis(500);

pub(super) enum Event {
    Stopped,
    Failed(u64, String),
    Copied {
        generation: u64,
        seen: isize,
        text: String,
    },
    Changed,
    Listed(Option<Content>),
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
    // A thread blocked reading the host's link would otherwise keep the helper from exiting.
    runtime.shutdown_timeout(Duration::ZERO);
}

// A listing can take longer than a refresh interval. Keep at most one native
// request outstanding and retire its result across a lock or permission change.
#[derive(Default, PartialEq, Eq)]
enum Listing {
    #[default]
    Idle,
    Waiting,
    Retired,
}

impl Listing {
    fn start(&mut self) -> bool {
        if *self != Self::Idle {
            return false;
        }
        *self = Self::Waiting;
        true
    }

    fn retire(&mut self) {
        if *self == Self::Waiting {
            *self = Self::Retired;
        }
    }

    fn finish(&mut self) -> bool {
        std::mem::take(self) == Self::Waiting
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
    listing: Listing,
    content: Option<Content>,
    sources: Sources,
    capture: Option<Capture>,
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
            listing: Listing::Idle,
            content: None,
            sources: Sources::default(),
            capture: None,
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
                _ = copies.tick(), if self.active().is_some() => self.copies(),
            }
        }
        self.stop().await;
    }

    async fn hear(&mut self, said: ToHelper) -> bool {
        match said {
            ToHelper::Capture { .. } if self.away.is_some() || !self.access.screen => {}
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
                    detail: format.detail,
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
            ToHelper::Clipboard { text } => {
                // A paste may follow the watch request before the first frame.
                if self.watched && self.away.is_none() && self.access.screen {
                    self.clipboard.put(&text);
                }
            }
            ToHelper::Ask => {
                if !self.access.screen {
                    CGRequestScreenCaptureAccess();
                } else if !self.access.input {
                    ask_control();
                }
            }
            ToHelper::Look => self.check_access(true).await,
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
        if let Some(earlier) = self
            .capture
            .take_if(|current| current.frames.generation != generation)
        {
            self.end_input();
            earlier.stop().await;
        }
        let content = self
            .content
            .as_ref()
            .ok_or("Kodosi Screen has not listed the screens yet")?;
        if let Some(capture) = &self.capture {
            capture.frames.configure(|current| *current = settings);
            return capture.update(content, wanted).await;
        }
        self.clipboard.settle();
        let frames = Frames::new(
            generation,
            settings,
            self.say.clone(),
            self.events.clone(),
            Event::Failed,
        );
        self.capture = Some(Capture::start(content, wanted, frames).await?);
        self.power.keep_awake(true);
        self.follow();
        Ok(())
    }

    fn follow(&self) {
        let capture = self
            .active()
            .map(|capture| (capture.source, capture.frames.generation));
        app::follow(capture, self.access.input);
    }

    fn end_input(&mut self) {
        app::follow(None, false);
        self.hands.let_go();
    }

    async fn stop(&mut self) {
        self.end_input();
        if let Some(capture) = self.capture.take() {
            capture.stop().await;
        }
        self.power.keep_awake(false);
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
                app::notice(None);
                self.tell(FromHelper::Stopped).await;
            }
            Event::Failed(generation, problem) => {
                if self
                    .active()
                    .is_some_and(|capture| capture.frames.generation == generation)
                {
                    self.fail(generation, problem).await;
                }
            }
            Event::Changed => {
                self.listing.retire();
                self.look().await;
            }
            Event::Listed(content) => self.listed(content).await,
            Event::Copied {
                generation,
                seen,
                text,
            } => {
                if self
                    .active()
                    .is_some_and(|capture| capture.frames.generation == generation)
                    && seen == self.clipboard.seen()
                {
                    self.tell(FromHelper::Copied { generation, text }).await;
                }
            }
        }
    }

    fn active(&self) -> Option<&Capture> {
        self.capture
            .as_ref()
            .filter(|_| self.away.is_none() && self.access.screen)
    }

    fn with_frames(&self, work: impl FnOnce(&Frames)) {
        if let Some(capture) = self.active() {
            work(&capture.frames);
        }
    }

    fn copies(&mut self) {
        let Some(generation) = self.active().map(|capture| capture.frames.generation) else {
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

    async fn play(&mut self, input: &Input) {
        let Some(source) = self.active().map(|capture| capture.source) else {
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
        self.check_access(false).await;
        let away = self.away_now();
        if away.is_some() || !self.access.screen {
            self.listing.retire();
            self.set_away(away).await;
        } else if self.listing.start() {
            let events = self.events.clone();
            Content::request(move |content| {
                drop(events.send(Event::Listed(content)));
            });
        }
    }

    async fn listed(&mut self, content: Option<Content>) {
        if !self.listing.finish() {
            self.look().await;
            return;
        }
        let Some(content) = content else {
            return;
        };
        // A lock notification can still be queued behind the reply.
        if let Some(away) = power::session_away() {
            self.slept = false;
            self.set_away(Some(away)).await;
            return;
        }
        if !CGPreflightScreenCaptureAccess() {
            self.check_access(false).await;
            return;
        }
        // Preserve the order on wake. The host resumes capture as soon as it
        // hears that the desktop is available, so install its fresh sources first.
        // A display can move without changing its dimensions or the published list.
        if let Some(capture) = self.active() {
            capture.refresh_origin(&content);
        }
        let sources = content.sources();
        self.content = Some(content);
        if !same(&sources, &self.sources) {
            self.sources = sources.clone();
            self.tell(FromHelper::Sources { sources }).await;
        }
        self.set_away(None).await;
    }

    async fn set_away(&mut self, away: Option<Away>) {
        if away != self.away {
            if away.is_some() {
                self.end_input();
                self.content = None;
            }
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

    async fn check_access(&mut self, reply: bool) {
        let access = access();
        let old = std::mem::replace(&mut self.access, access);
        if old != access {
            if !access.screen {
                self.listing.retire();
                self.content = None;
            }
            if self.capture.is_some() {
                if !access.input || !access.screen {
                    self.hands.let_go();
                }
                self.follow();
            }
        }
        if reply || old != access {
            self.tell(FromHelper::Access { access }).await;
        }
        if old.screen && !access.screen {
            self.sources = Sources::default();
            self.tell(FromHelper::Sources {
                sources: Sources::default(),
            })
            .await;
        }
    }

    async fn tell(&self, message: FromHelper) {
        drop(self.say.send(link::json(&message)).await);
    }
}

fn same(sources: &Sources, known: &Sources) -> bool {
    fn by_id(sources: &Sources) -> Vec<&screen::link::Window> {
        let mut windows: Vec<_> = sources.windows.iter().collect();
        windows.sort_unstable_by_key(|window| window.id);
        windows
    }
    sources.displays == known.displays
        && (sources.windows == known.windows
            || (sources.windows.len() == known.windows.len() && by_id(sources) == by_id(known)))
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

#[cfg(test)]
mod tests {
    use super::{Listing, same};
    use screen::link::{Sources, Window};

    #[test]
    fn a_slow_listing_is_coalesced_and_cannot_cross_a_lock() {
        let mut listing = Listing::default();
        assert!(listing.start());
        assert!(!listing.start());
        listing.retire();
        listing.retire();
        assert!(!listing.start());
        assert!(!listing.finish());
        assert!(listing.start());
        assert!(listing.finish());
        assert!(!listing.finish());
    }

    #[test]
    fn order_changes_are_free_but_a_renamed_window_is_published() {
        let known = Sources {
            displays: Vec::new(),
            windows: [1, 2]
                .map(|id| Window {
                    id,
                    app: "Editor".into(),
                    title: format!("Document {id}"),
                    width: 400.0,
                    height: 300.0,
                    scale: 2.0,
                })
                .into(),
        };
        let mut current = known.clone();
        current.windows.reverse();
        assert!(same(&current, &known));
        current.windows[0].title.push('!');
        assert!(!same(&current, &known));
        current.windows.clear();
        assert!(!same(&current, &known));
    }
}
