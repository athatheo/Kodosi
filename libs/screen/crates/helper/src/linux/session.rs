use std::{collections::HashMap, sync::Arc, time::Duration};

use bytes::Bytes;
use futures_util::StreamExt as _;
use screen::link::{
    self, Access, Away, Display, FromHelper, Notice, Source, Sources, ToHelper, VERSION,
};
use stream::{Region, viewer::Input};
use stream_encode::{Encoder, Settings};
use tokio::{sync::mpsc, time::Instant};
use zbus::OwnedObjectPath;

use super::{
    Arguments, FIRST_LOOK, Told,
    away::Watch,
    capture::{Video, Wanted},
    clipboard::Clipboard,
    hand::Hand,
    input::{Hands, Placed},
    notice::Tray,
    portal::{Desktop, Grant, Portal, Problem, Shared},
};
use crate::common::{Frames, lets_go, read, write};

pub(super) const MESSAGES: usize = 64;
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(2);
const RESTORE_LIMIT: Duration = Duration::from_secs(20);
const ASK_LIMIT: Duration = Duration::from_mins(5);
/// GNOME closes the portal session on screen lock, so a close waits this long to check for a lock.
const LOCKING: Duration = Duration::from_secs(1);
const POINTER_SHOWING: Duration = Duration::from_millis(100);

pub(super) enum Event {
    Reached(Option<(Portal, bool)>),
    Started {
        asked: bool,
        desktop: Result<Desktop, Problem>,
    },
    Closed,
    Settled,
    Stopped,
    Copied {
        generation: u64,
        text: String,
    },
    Failed(u64, String),
    Disconnected(String),
    Redraw,
    Changed,
    Sized {
        node: u32,
        pixels: (u32, u32),
    },
    Placed(Vec<Placed>),
}

impl Told for Event {
    fn stopped() -> Self {
        Self::Stopped
    }

    fn changed() -> Self {
        Self::Changed
    }
}

pub(super) async fn serve(arguments: Arguments) {
    let (say, saying) = mpsc::channel(MESSAGES);
    tokio::spawn(write(saying));
    let (events, hearing) = mpsc::unbounded_channel();
    let (reached, watch) = tokio::join!(reach(), Watch::start(events.clone()));
    let (portal, preauthorized) = reached.unzip();
    let tray = Tray::start(events.clone(), None);
    let mut session = Session {
        say,
        events,
        portal,
        reaching: false,
        preauthorized: preauthorized.unwrap_or_default(),
        grant: Grant::read(arguments.grant),
        access: Access::default(),
        away: None,
        watch,
        watched: false,
        sharing: Sharing::Off,
        sources: Sources::default(),
        scales: HashMap::new(),
        streamed: HashMap::new(),
        placed: Vec::new(),
        places: HashMap::new(),
        capture: None,
        frames: None,
        tray,
        awake: None,
        hand: Arc::default(),
        pointed: None,
        copied: None,
    };
    session.hello(arguments.token).await;
    session.run(hearing).await;
}

async fn reach() -> Option<(Portal, bool)> {
    tokio::time::timeout(FIRST_LOOK, async {
        let portal = Portal::connect().await?;
        let preauthorized = portal.preauthorized().await;
        Some((portal, preauthorized))
    })
    .await
    .ok()
    .flatten()
}

struct Session {
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<Event>,
    portal: Option<Portal>,
    reaching: bool,
    preauthorized: bool,
    grant: Grant,
    access: Access,
    away: Option<Away>,
    watch: Watch,
    watched: bool,
    sharing: Sharing,
    sources: Sources,
    scales: HashMap<Place, f64>,
    streamed: HashMap<u32, Streamed>,
    placed: Vec<Placed>,
    places: HashMap<u32, usize>,
    capture: Option<u32>,
    frames: Option<Arc<Frames>>,
    tray: Tray,
    awake: Option<OwnedObjectPath>,
    hand: Arc<Hand>,
    pointed: Option<(Instant, (f64, f64))>,
    copied: Option<String>,
}

enum Sharing {
    Off,
    Starting,
    On(Linked),
    Settling,
}

struct Linked {
    video: Video,
    hands: Option<Hands>,
    clipboard: Option<Clipboard>,
    closing: tokio::task::JoinHandle<()>,
    desktop: Desktop,
}

impl Drop for Linked {
    fn drop(&mut self) {
        self.closing.abort();
    }
}

type Place = (i64, i64, i64, i64);

impl Session {
    async fn hello(&mut self, token: String) {
        self.access = self.granted();
        self.away = self.watch.away();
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
        loop {
            let pointed = self.pointed.map(|(at, _)| at);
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
                () = tokio::time::sleep_until(pointed.unwrap_or_else(Instant::now)), if pointed.is_some() => {
                    self.point();
                }
            }
        }
        self.stop().await;
        self.sharing = Sharing::Off;
        self.tray.end().await;
    }

    async fn hear(&mut self, said: ToHelper) -> bool {
        match said {
            ToHelper::Capture {
                generation,
                source,
                size,
                region,
                width,
                height,
                format,
                bitrate,
                pace,
            } => {
                let settings = Settings {
                    format,
                    bitrate,
                    pace,
                };
                let shown =
                    self.capture(generation, source, size, region, (width, height), settings);
                if let Err(problem) = shown.await {
                    self.fail(Some(generation), problem).await;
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
            ToHelper::Input { input } => self.play(input),
            ToHelper::Fence { serial, target, .. } => {
                self.stop().await;
                self.tell(FromHelper::Fenced {
                    serial,
                    accepted: target.is_none(),
                })
                .await;
            }
            ToHelper::WindowInput { .. } => return false,
            ToHelper::Notice { notice } => self.notice(notice).await,
            ToHelper::Clipboard { text } => {
                if !self.watched || self.away.is_some() || !self.access.screen {
                    return true;
                }
                self.copied = Some(text.clone());
                if let Some(clipboard) = self.linked().and_then(|linked| linked.clipboard.as_ref())
                {
                    clipboard.put(text);
                }
            }
            ToHelper::Ask => self.ask().await,
            ToHelper::Look => {
                self.access = self.granted();
                self.tell(FromHelper::Access {
                    access: self.access,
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
        source: Source,
        size: (f64, f64),
        region: Option<Region>,
        pixels: (u32, u32),
        settings: Settings,
    ) -> Result<(), String> {
        let Source::Display { id } = source else {
            return Err("Kodosi Screen shares displays on Linux, not windows".to_owned());
        };
        let Some(linked) = self.linked() else {
            return Err("the desktop does not share the screen yet".to_owned());
        };
        let shared = display(&linked.desktop, id).ok_or("the display is gone")?;
        let known = self.known(&shared);
        if !same_size(known.points, size) {
            return Ok(());
        }
        let frames = if let Some(frames) = &self.frames
            && frames.generation == generation
        {
            frames.configure(|current| *current = settings);
            Arc::clone(frames)
        } else {
            self.pointed = None;
            let frames = Frames::new(
                generation,
                settings,
                self.say.clone(),
                self.events.clone(),
                Event::Failed,
                || Event::Redraw,
                Encoder::with_imports,
            );
            self.frames = Some(Arc::clone(&frames));
            frames
        };
        if let Some(linked) = self.linked() {
            if let Some(clipboard) = &linked.clipboard {
                clipboard.follow(Some(generation));
            }
            linked.video.show(
                Wanted {
                    node: shared.node,
                    origin: known.origin,
                    logical: known.points,
                    stream: known.pixels,
                    region,
                    width: pixels.0,
                    height: pixels.1,
                },
                frames,
            );
        }
        self.capture = Some(id);
        if self.awake.is_none()
            && let Some(portal) = &self.portal
        {
            self.awake = portal.inhibit().await;
        }
        Ok(())
    }

    async fn stop(&mut self) {
        if let Some(linked) = self.linked() {
            if let Some(clipboard) = &linked.clipboard {
                clipboard.follow(None);
            }
            linked.video.hide();
        }
        self.capture = None;
        self.pointed = None;
        self.copied = None;
        self.frames = None;
        if let (Some(portal), Some(awake)) = (&self.portal, self.awake.take()) {
            portal.uninhibit(&awake).await;
        }
    }

    async fn fail(&mut self, generation: Option<u64>, problem: String) {
        self.stop().await;
        self.unshare().await;
        self.tell(FromHelper::Failed {
            generation,
            problem,
        })
        .await;
    }

    fn with_frames(&self, work: impl FnOnce(&Frames)) {
        if let Some(frames) = &self.frames {
            work(frames);
        }
    }

    fn play(&mut self, input: Input) {
        if self.hand.busy() && !lets_go(&input) {
            return;
        }
        let (Some(id), Some(linked)) = (self.capture, self.linked()) else {
            return;
        };
        let (Some(hands), Some(shared), true) = (
            &linked.hands,
            display(&linked.desktop, id),
            self.access.input,
        ) else {
            return;
        };
        let pointed = match input {
            Input::Mouse { x, y, .. } => Some((x, y)),
            Input::Key { .. } | Input::Text { .. } => None,
        };
        hands.play(input, self.known(&shared).origin);
        if let Some(at) = pointed {
            self.pointed = Some((Instant::now() + POINTER_SHOWING, at));
        }
    }

    fn point(&mut self) {
        let Some((_, at)) = self.pointed.take() else {
            return;
        };
        let (Some(id), Some(linked)) = (self.capture, self.linked()) else {
            return;
        };
        if let Some(shared) = display(&linked.desktop, id) {
            let origin = self.known(&shared).origin;
            if !self.hand.showed((origin.0 + at.0, origin.1 + at.1)) {
                linked.video.point(at);
            }
        }
    }

    async fn notice(&mut self, notice: Option<Notice>) {
        let first = notice.is_some() && !self.watched;
        self.watched = notice.is_some();
        self.tray.show(notice);
        if !self.watched {
            self.stop().await;
            self.unshare().await;
            return;
        }
        if first {
            self.watch.wake();
        }
        self.share();
    }

    async fn ask(&mut self) {
        let Some(portal) = self.portal.clone() else {
            return;
        };
        if self.access.screen && self.access.input {
            return;
        }
        if portal.preauthorize().await {
            self.preauthorized = true;
            self.allow(self.granted()).await;
            self.share();
            return;
        }
        if !matches!(self.sharing, Sharing::Off) {
            return;
        }
        self.sharing = Sharing::Starting;
        let events = self.events.clone();
        tokio::spawn(async move {
            let desktop = portal.start(None, ASK_LIMIT).await;
            drop(events.send(Event::Started {
                asked: true,
                desktop,
            }));
        });
    }

    fn share(&mut self) {
        if !self.shows() || !self.access.screen || !matches!(self.sharing, Sharing::Off) {
            return;
        }
        let Some(portal) = self.portal.clone() else {
            return;
        };
        self.sharing = Sharing::Starting;
        let restore = self.grant.token();
        let events = self.events.clone();
        tokio::spawn(async move {
            let desktop = portal.start(restore, RESTORE_LIMIT).await;
            drop(events.send(Event::Started {
                asked: false,
                desktop,
            }));
        });
    }

    const fn shows(&self) -> bool {
        self.watched && self.away.is_none()
    }

    fn linked(&self) -> Option<&Linked> {
        match &self.sharing {
            Sharing::On(linked) => Some(linked),
            Sharing::Off | Sharing::Starting | Sharing::Settling => None,
        }
    }

    async fn unshare(&mut self) {
        self.capture = None;
        self.copied = None;
        self.frames = None;
        if matches!(self.sharing, Sharing::On(_)) {
            self.sharing = Sharing::Off;
        }
        self.allow(self.granted()).await;
    }

    async fn started(&mut self, asked: bool, desktop: Result<Desktop, Problem>) {
        if matches!(self.sharing, Sharing::Starting) {
            self.sharing = Sharing::Off;
        }
        match desktop {
            Ok(desktop) => {
                self.grant.keep(desktop.token.clone(), desktop.input).await;
                if self.shows() && matches!(self.sharing, Sharing::Off) {
                    self.link(desktop).await;
                }
            }
            Err(Problem::Declined) => {
                if !asked {
                    self.grant.forget().await;
                }
                if let Some(portal) = &self.portal {
                    self.preauthorized = portal.preauthorized().await;
                }
            }
            Err(Problem::Failed(problem)) => {
                if self.watched {
                    self.tell(FromHelper::Failed {
                        generation: None,
                        problem,
                    })
                    .await;
                }
            }
        }
        self.allow(self.granted()).await;
    }

    async fn link(&mut self, desktop: Desktop) {
        let Some(video) = desktop.pipewire().await.ok().and_then(|remote| {
            Video::open(
                remote,
                self.say.clone(),
                self.events.clone(),
                Arc::clone(&self.hand),
            )
        }) else {
            return;
        };
        let Ok(mut closed) = desktop.closing().await else {
            return;
        };
        let hands = if desktop.input {
            let hand = Arc::clone(&self.hand);
            let events = self.events.clone();
            desktop
                .eis()
                .await
                .ok()
                .map(|eis| Hands::start(eis, hand, events))
        } else {
            None
        };
        let clipboard = if desktop.clipboard {
            Clipboard::start(&desktop, self.events.clone()).await
        } else {
            None
        };
        let events = self.events.clone();
        let closing = tokio::spawn(async move {
            if closed.next().await.is_some() {
                drop(events.send(Event::Closed));
            }
        });
        self.streamed.clear();
        self.placed.clear();
        self.places.clear();
        self.sharing = Sharing::On(Linked {
            video,
            hands,
            clipboard,
            closing,
            desktop,
        });
        self.tell_sources().await;
    }

    async fn event(&mut self, event: Event) {
        match event {
            Event::Reached(reached) => {
                self.reaching = false;
                if let Some((portal, preauthorized)) = reached {
                    self.portal = Some(portal);
                    self.preauthorized = preauthorized;
                    self.allow(self.granted()).await;
                    self.share();
                }
            }
            Event::Started { asked, desktop } => self.started(asked, desktop).await,
            Event::Closed => {
                if self.linked().is_some() {
                    self.stop().await;
                    self.unshare().await;
                    self.sharing = Sharing::Settling;
                    let events = self.events.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(LOCKING).await;
                        drop(events.send(Event::Settled));
                    });
                }
            }
            Event::Settled => {
                if matches!(self.sharing, Sharing::Settling) {
                    self.sharing = Sharing::Off;
                }
                self.look_away().await;
                if self.away.is_none() {
                    self.stopped().await;
                }
            }
            Event::Stopped => self.stopped().await,
            Event::Copied { generation, text } => {
                if self.watched
                    && self.away.is_none()
                    && self.access.screen
                    && self
                        .frames
                        .as_ref()
                        .is_some_and(|frames| frames.generation == generation)
                    && self.copied.as_ref() != Some(&text)
                {
                    self.copied = Some(text.clone());
                    self.tell(FromHelper::Copied { generation, text }).await;
                }
            }
            Event::Failed(generation, problem) => {
                if self
                    .frames
                    .as_ref()
                    .is_some_and(|frames| frames.generation == generation)
                {
                    self.fail(Some(generation), problem).await;
                }
            }
            Event::Disconnected(problem) => {
                if self.linked().is_some() {
                    self.fail(None, problem).await;
                }
            }
            Event::Redraw => {
                if let Some(linked) = self.linked() {
                    linked.video.redraw();
                }
            }
            Event::Changed => self.look().await,
            Event::Sized { node, pixels } => self.sized(node, pixels).await,
            Event::Placed(placed) => self.placed(placed).await,
        }
    }

    async fn stopped(&mut self) {
        self.stop().await;
        self.unshare().await;
        self.tray.show(None);
        self.tell(FromHelper::Stopped).await;
    }

    async fn look(&mut self) {
        if self.portal.is_none() && !self.reaching {
            self.reaching = true;
            let events = self.events.clone();
            tokio::spawn(async move { drop(events.send(Event::Reached(reach().await))) });
        }
        self.look_away().await;
        if self.away.is_some() {
            if self.linked().is_some() {
                self.stop().await;
                self.unshare().await;
            }
        } else {
            self.share();
        }
    }

    async fn look_away(&mut self) {
        let away = self.watch.away();
        if away != self.away {
            self.away = away;
            self.tell(FromHelper::Away { away }).await;
        }
    }

    async fn sized(&mut self, node: u32, pixels: (u32, u32)) {
        let Some(shared) = self.linked().and_then(|linked| {
            linked
                .desktop
                .displays
                .iter()
                .find(|shared| shared.node == node)
                .copied()
        }) else {
            return;
        };
        if pixels.0 == 0 || pixels.1 == 0 || shared.width <= 0.0 || shared.height <= 0.0 {
            return;
        }
        let scale = if let Some(streamed) = self.streamed.get(&node) {
            streamed.scale
        } else {
            let scale = scale((shared.width, shared.height), pixels);
            self.scales.insert(place(&shared), scale);
            scale
        };
        self.streamed.insert(node, Streamed { pixels, scale });
        self.tell_sources().await;
    }

    async fn placed(&mut self, placed: Vec<Placed>) {
        if placed.len() != self.placed.len() {
            self.places.clear();
        }
        if let Some(linked) = self.linked() {
            let found: Vec<(u32, usize)> = linked
                .desktop
                .displays
                .iter()
                .filter(|shared| !self.places.contains_key(&shared.node))
                .filter_map(|shared| {
                    let known = self.known(shared);
                    let index = placed.iter().position(|place| holds(place, &known))?;
                    Some((shared.node, index))
                })
                .collect();
            self.places.extend(found);
        }
        self.placed = placed;
        self.tell_sources().await;
    }

    fn known(&self, shared: &Shared) -> Known {
        let placed = self
            .places
            .get(&shared.node)
            .and_then(|index| self.placed.get(*index))
            .filter(|placed| placed.scale > 0.0);
        let streamed = self.streamed.get(&shared.node);
        let scale = placed
            .map(|placed| placed.scale)
            .or_else(|| streamed.map(|streamed| streamed.scale))
            .or_else(|| self.scales.get(&place(shared)).copied())
            .unwrap_or(1.0);
        let points = match (streamed, placed) {
            (Some(streamed), _) => points(streamed.pixels, scale),
            (None, Some(placed)) => (placed.width, placed.height),
            (None, None) => (shared.width, shared.height),
        };
        Known {
            origin: placed.map_or((shared.x, shared.y), |placed| (placed.x, placed.y)),
            points,
            scale,
            pixels: streamed.map(|streamed| streamed.pixels),
        }
    }

    async fn tell_sources(&mut self) {
        let Some(linked) = self.linked() else {
            return;
        };
        let displays = (1..)
            .zip(&linked.desktop.displays)
            .map(|(id, shared)| {
                let known = self.known(shared);
                Display {
                    id,
                    width: known.points.0,
                    height: known.points.1,
                    scale: known.scale,
                }
            })
            .collect();
        let sources = Sources {
            displays,
            windows: Vec::new(),
        };
        if sources != self.sources {
            self.sources = sources.clone();
            self.tell(FromHelper::Sources { sources }).await;
        }
    }

    fn granted(&self) -> Access {
        let kept = self.grant.token().is_some();
        let linked = self.linked().map(|linked| linked.desktop.input);
        Access {
            screen: self.preauthorized || kept || linked.is_some(),
            input: self.preauthorized || (kept && self.grant.input()) || linked == Some(true),
        }
    }

    async fn allow(&mut self, access: Access) {
        if access != self.access {
            self.access = access;
            self.tell(FromHelper::Access { access }).await;
        }
    }

    async fn tell(&self, message: FromHelper) {
        drop(self.say.send(link::json(&message)).await);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Streamed {
    pixels: (u32, u32),
    scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Known {
    origin: (f64, f64),
    points: (f64, f64),
    scale: f64,
    pixels: Option<(u32, u32)>,
}

fn points(pixels: (u32, u32), scale: f64) -> (f64, f64) {
    (f64::from(pixels.0) / scale, f64::from(pixels.1) / scale)
}

fn holds(placed: &Placed, known: &Known) -> bool {
    let near = |one: f64, other: f64| (one - other).abs() < 1.0;
    near(placed.x, known.origin.0)
        && near(placed.y, known.origin.1)
        && near(placed.width, known.points.0)
        && near(placed.height, known.points.1)
}

fn scale(points: (f64, f64), pixels: (u32, u32)) -> f64 {
    let (width, height) = (f64::from(pixels.0), f64::from(pixels.1));
    let (across, down) = if (points.0 >= points.1) == (width >= height) {
        points
    } else {
        (points.1, points.0)
    };
    (width / across).max(height / down)
}

pub(super) fn same_size(one: (f64, f64), other: (f64, f64)) -> bool {
    const ROUNDING: f64 = 0.001;
    (one.0 - other.0).abs() < ROUNDING && (one.1 - other.1).abs() < ROUNDING
}

fn display(desktop: &Desktop, id: u32) -> Option<Shared> {
    let index = usize::try_from(id.checked_sub(1)?).ok()?;
    desktop.displays.get(index).copied()
}

fn place(shared: &Shared) -> Place {
    (
        shared.x.round() as i64,
        shared.y.round() as i64,
        shared.width.round() as i64,
        shared.height.round() as i64,
    )
}
