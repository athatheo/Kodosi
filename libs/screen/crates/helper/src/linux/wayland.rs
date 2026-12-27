use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use bytes::Bytes;
use futures_util::StreamExt as _;
use screen::link::{self, Access, Away, Display, Notice, Source, Sources, Window, WindowId};
use stream::viewer::Input;
use stream_encode::{Encoder, Output};
use tokio::{sync::mpsc, task::JoinHandle, time::Instant};
use zbus::MessageStream;

use super::{
    FIRST_LOOK,
    away::{Presence, Watch},
    capture::{Video, Wanted},
    clipboard::Clipboard,
    hand::{Hand, Pending, placed},
    input::{Placed, Player},
    notice::Tray,
    portal::{self, Awake, Grant, Portal, Problem, Shared},
};
use crate::{
    common::{Frames, Permitted, Places},
    desktop::{Desktop, Event},
    session::Session,
};

const RESTORE_LIMIT: Duration = Duration::from_secs(20);
const ASK_LIMIT: Duration = Duration::from_mins(5);
const SETTLING: Duration = Duration::from_secs(1);
const POINTER_SHOWING: Duration = Duration::from_millis(100);

/// What a worker of the desktop has for it.
pub(super) type Step = Box<dyn FnOnce(&mut Wayland) + Send>;
pub(super) type Steps = mpsc::UnboundedSender<Step>;

pub(super) async fn serve(say: mpsc::Sender<Bytes>, places: Places, grant: PathBuf) {
    let (events, hearing) = mpsc::unbounded_channel();
    let (reached, watch) = tokio::join!(reach(), Watch::start(events.clone(), Default::default()));
    let (portal, preauthorized) = reached.unzip();
    let (steps, taken) = mpsc::unbounded_channel();
    let desktop = Wayland {
        places,
        tray: Tray::start(events.clone(), false),
        events: events.clone(),
        steps,
        taken,
        portal,
        reaching: false,
        preauthorized: preauthorized.unwrap_or_default(),
        grant: Grant::read(grant),
        watch,
        watched: false,
        sharing: Sharing::Off,
        sources: Sources::default(),
        scales: HashMap::new(),
        streamed: HashMap::new(),
        placed: Vec::new(),
        found: HashMap::new(),
        hand: Arc::default(),
        pointed: None,
    };
    Session::new(desktop, say, events).run(hearing).await;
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

pub(super) struct Wayland {
    places: Places,
    events: mpsc::UnboundedSender<Event>,
    steps: Steps,
    taken: mpsc::UnboundedReceiver<Step>,
    portal: Option<Portal>,
    reaching: bool,
    preauthorized: bool,
    grant: Grant,
    watch: Watch,
    tray: Tray,
    watched: bool,
    sharing: Sharing,
    sources: Sources,
    scales: HashMap<Area, f64>,
    streamed: HashMap<u32, Streamed>,
    placed: Vec<Placed>,
    /// Which of the placed regions each stream shows.
    found: HashMap<u32, usize>,
    hand: Arc<Hand>,
    /// When and where on the desktop, and where on the display, the pointer has to show.
    pointed: Option<(Instant, (f64, f64), (f64, f64))>,
}

enum Sharing {
    Off,
    Starting,
    On(Linked),
    /// It just ended by itself. The next start waits until it is clear why: someone stopped it at
    /// the computer, the screen locked, which closes the portal session on GNOME, or this problem.
    Settling {
        problem: Option<String>,
        _closing: Option<Closing>,
    },
}

struct Linked {
    video: Video,
    hands: Option<Player>,
    clipboard: Option<Clipboard>,
    closing: Option<Closing>,
    desktop: portal::Desktop,
    _awake: Option<Awake>,
}

/// Listen for the portal session to close until this subscription ends.
struct Closing(JoinHandle<()>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.abort();
    }
}

type Area = (i64, i64, i64, i64);

impl Wayland {
    /// Runs `work` beside the session, and then `after` with what came of it.
    fn begin<R: Send + 'static>(
        &self,
        work: impl Future<Output = R> + 'static,
        after: impl FnOnce(&mut Self, R) + Send + 'static,
    ) {
        let steps = self.steps.clone();
        tokio::task::spawn_local(async move {
            let result = work.await;
            drop(steps.send(Box::new(move |desktop| after(desktop, result))));
        });
    }

    fn shows(&self) -> bool {
        self.watched && self.watch.away().is_none()
    }

    fn share(&mut self) {
        if self.shows() && self.access().screen {
            self.start_sharing(self.grant.token(), RESTORE_LIMIT, false);
        }
    }

    fn start_sharing(&mut self, restore: Option<String>, limit: Duration, asked: bool) {
        let (Some(portal), Sharing::Off) = (self.portal.clone(), &self.sharing) else {
            return;
        };
        self.sharing = Sharing::Starting;
        self.streamed.clear();
        self.placed.clear();
        self.found.clear();
        let grant = self.grant.clone();
        self.begin(
            async move {
                let started = portal.start(restore, limit).await;
                let grant = match &started {
                    Ok(desktop) => grant.keep(desktop.token.clone(), desktop.input).await,
                    Err(Problem::Declined) if !asked => grant.keep(None, false).await,
                    Err(_) => grant,
                };
                let preauthorized = match &started {
                    Err(Problem::Declined) => Some(portal.preauthorized().await),
                    _ => None,
                };
                (started, grant, preauthorized)
            },
            |desktop, (started, grant, preauthorized)| {
                desktop.grant = grant;
                desktop.preauthorized = preauthorized.unwrap_or(desktop.preauthorized);
                desktop.started(started);
            },
        );
    }

    fn started(&mut self, started: Result<portal::Desktop, Problem>) {
        match (started, &self.portal) {
            (Ok(desktop), Some(portal)) if self.shows() => {
                let link = link(
                    portal.clone(),
                    desktop,
                    self.steps.clone(),
                    self.events.clone(),
                    Arc::clone(&self.places),
                    Arc::clone(&self.hand),
                    self.watch.presence.clone(),
                );
                self.begin(link, Self::linked_up);
            }
            (Err(Problem::Failed(problem)), _) if self.watched => self.ended(Some(problem)),
            _ => self.sharing = Sharing::Off,
        }
    }

    fn linked_up(&mut self, linked: Option<(Linked, MessageStream)>) {
        if !matches!(self.sharing, Sharing::Starting) {
            return;
        }
        let Some((mut linked, mut closed)) = linked.filter(|_| self.shows()) else {
            self.sharing = Sharing::Off;
            return;
        };
        let steps = self.steps.clone();
        linked.closing = Some(Closing(tokio::spawn(async move {
            if closed.next().await.is_some() {
                drop(steps.send(Box::new(|desktop| desktop.ended(None))));
            }
        })));
        self.sharing = Sharing::On(linked);
        let placed = std::mem::take(&mut self.placed);
        self.placed(placed);
    }

    fn unshare(&mut self) {
        if matches!(self.sharing, Sharing::On(_)) {
            self.sharing = Sharing::Off;
        }
    }

    /// Without a problem, the portal closed the session.
    pub(super) fn ended(&mut self, problem: Option<String>) {
        let closing = match &mut self.sharing {
            Sharing::Off => return,
            Sharing::Settling { problem: known, .. } => {
                if problem.is_none() {
                    *known = None;
                }
                return;
            }
            Sharing::Starting => None,
            Sharing::On(linked) => linked.closing.take(),
        };
        self.sharing = Sharing::Settling {
            problem,
            _closing: closing,
        };
        self.begin(tokio::time::sleep(SETTLING), |desktop, ()| {
            let settled = std::mem::replace(&mut desktop.sharing, Sharing::Off);
            let Sharing::Settling { problem, .. } = settled else {
                return;
            };
            let event = match problem {
                Some(problem) => Event::Failed(None, problem),
                None if desktop.watch.away().is_none() => Event::Stopped,
                None => return,
            };
            drop(desktop.events.send(event));
        });
    }

    fn linked(&self) -> Option<&Linked> {
        match &self.sharing {
            Sharing::On(linked) => Some(linked),
            Sharing::Off | Sharing::Starting | Sharing::Settling { .. } => None,
        }
    }

    fn display(&self, source: Source) -> Option<Shared> {
        let Source::Display { id } = source else {
            return None;
        };
        let index = usize::try_from(id.checked_sub(1)?).ok()?;
        self.linked()?.desktop.displays.get(index).copied()
    }

    fn show(&self, request: link::Capture, frames: &Arc<Frames>) -> Result<(), String> {
        let linked = self.linked();
        let linked = linked.ok_or("the desktop does not share the screen yet")?;
        let shared = self.display(request.source).ok_or("the display is gone")?;
        let known = self.known(&shared);
        linked.video.show(
            Wanted {
                node: shared.node,
                origin: known.origin,
                logical: known.points,
                stream: known.pixels,
                region: request.region,
                width: request.width,
                height: request.height,
            },
            Arc::clone(frames),
        );
        Ok(())
    }

    pub(super) fn sized(&mut self, node: u32, pixels: (u32, u32)) {
        let displays = self.linked().map(|linked| &linked.desktop.displays);
        let shared = displays.and_then(|displays| displays.iter().find(|at| at.node == node));
        let Some(shared) = shared.copied() else {
            return;
        };
        if pixels.0 == 0 || pixels.1 == 0 || shared.width <= 0.0 || shared.height <= 0.0 {
            return;
        }
        let scale = if let Some(streamed) = self.streamed.get(&node) {
            streamed.scale
        } else {
            let scale = scale((shared.width, shared.height), pixels);
            self.scales.insert(area(&shared), scale);
            scale
        };
        self.streamed.insert(node, Streamed { pixels, scale });
        self.list();
    }

    pub(super) fn placed(&mut self, placed: Vec<Placed>) {
        if placed.len() != self.placed.len() {
            self.found.clear();
        }
        let displays = self.linked().map(|linked| linked.desktop.displays.clone());
        for shared in displays.iter().flatten() {
            let known = self.known(shared);
            if let Some(index) = placed.iter().position(|place| holds(place, &known)) {
                self.found.entry(shared.node).or_insert(index);
            }
        }
        self.placed = placed;
        self.list();
    }

    fn known(&self, shared: &Shared) -> Known {
        let placed = self
            .found
            .get(&shared.node)
            .and_then(|index| self.placed.get(*index))
            .filter(|placed| placed.scale > 0.0);
        let streamed = self.streamed.get(&shared.node);
        let scale = placed
            .map(|placed| placed.scale)
            .or_else(|| streamed.map(|streamed| streamed.scale))
            .or_else(|| self.scales.get(&area(shared)).copied())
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

    fn list(&mut self) {
        let Some(linked) = self.linked() else {
            return;
        };
        let displays = (1..).zip(&linked.desktop.displays).map(|(id, shared)| {
            let known = self.known(shared);
            Display {
                id,
                width: known.points.0,
                height: known.points.1,
                scale: known.scale,
            }
        });
        self.sources = Sources {
            displays: displays.collect(),
            windows: Vec::new(),
        };
    }
}

async fn link(
    portal: Portal,
    desktop: portal::Desktop,
    steps: Steps,
    events: mpsc::UnboundedSender<Event>,
    places: Places,
    hand: Arc<Hand>,
    presence: Presence,
) -> Option<(Linked, MessageStream)> {
    let remote = desktop.pipewire().await.ok()?;
    let video = Video::open(remote, places, steps.clone(), Arc::clone(&hand))?;
    let closed = desktop.closing().await.ok()?;
    let hands = if desktop.input {
        let eis = desktop.eis().await.ok();
        eis.map(|eis| Player::start(eis, hand, steps))
    } else {
        None
    };
    let clipboard = if desktop.clipboard {
        Clipboard::start(&desktop, events, presence).await
    } else {
        None
    };
    let linked = Linked {
        video,
        hands,
        clipboard,
        closing: None,
        desktop,
        _awake: portal.stay_awake().await,
    };
    Some((linked, closed))
}

impl Desktop for Wayland {
    type Capture = Arc<Frames>;
    /// Where on the desktop the pointer goes.
    type Place = Option<(f64, f64)>;

    fn access(&self) -> Access {
        let kept = self.grant.token().is_some();
        let linked = self.linked().map(|linked| linked.desktop.input);
        Access {
            screen: self.preauthorized || kept || linked.is_some(),
            input: self.preauthorized || (kept && self.grant.input()) || linked == Some(true),
        }
    }

    fn away(&self) -> Option<Away> {
        self.watch.away()
    }

    fn wake(&mut self) {
        self.watch.wake();
    }

    async fn look(&mut self, away: bool) {
        if self.portal.is_none() && !self.reaching {
            self.reaching = true;
            self.begin(reach(), |desktop, reached| {
                desktop.reaching = false;
                if let Some((portal, preauthorized)) = reached {
                    desktop.portal = Some(portal);
                    desktop.preauthorized = preauthorized;
                    desktop.share();
                }
            });
        }
        if away || !self.watched {
            self.unshare();
        } else {
            self.share();
        }
    }

    async fn news(&mut self) {
        let pointed = self.pointed;
        let shown = pointed.map_or_else(Instant::now, |(at, ..)| at);
        tokio::select! {
            Some(step) = self.taken.recv() => step(self),
            () = tokio::time::sleep_until(shown), if pointed.is_some() => {
                // `KWin` sometimes sends no frame when only the pointer moves.
                if let Some((_, at, on_display)) = self.pointed.take()
                    && !self.hand.showed(at)
                    && let Some(linked) = self.linked()
                {
                    linked.video.point(on_display);
                }
            }
        }
    }

    fn sources(&self) -> Option<&Sources> {
        Some(&self.sources)
    }

    fn permitted(&self) -> Permitted {
        let presence = self.watch.presence.clone();
        Box::new(move || presence.away().is_none())
    }

    fn encoder() -> fn(stream::Settings, Arc<dyn Output>) -> Encoder {
        Encoder::with_imports
    }

    async fn start(
        &mut self,
        request: link::Capture,
        _: Option<&Window>,
        frames: Arc<Frames>,
    ) -> Result<Arc<Frames>, String> {
        self.show(request, &frames)?;
        Ok(frames)
    }

    async fn update(
        &mut self,
        capture: &mut Arc<Frames>,
        request: link::Capture,
        _: Option<&Window>,
    ) -> Result<bool, String> {
        self.show(request, capture).map(|()| true)
    }

    async fn stop(&mut self, mut capture: Arc<Frames>) {
        self.pointed = None;
        self.hand.forget_position();
        if let Some(linked) = self.linked() {
            linked.video.hide();
        }
        self.let_go(&mut capture).await;
    }

    fn redraw(&self, _: &Arc<Frames>) {
        if let Some(linked) = self.linked() {
            linked.video.redraw();
        }
    }

    async fn reach(
        &mut self,
        capture: &mut Arc<Frames>,
        input: &Input,
        _: bool,
        _: bool,
    ) -> Option<Self::Place> {
        let shared = self.display(capture.source)?;
        Some(placed(input, self.known(&shared).origin))
    }

    async fn raise(&mut self, _: WindowId) -> bool {
        false
    }

    async fn play(
        &mut self,
        capture: &mut Arc<Frames>,
        input: Input,
        at: Self::Place,
        _: bool,
    ) -> bool {
        let Some(hands) = self.linked().and_then(|linked| linked.hands.as_ref()) else {
            return false;
        };
        let on_display = placed(&input, (0.0, 0.0));
        hands.play(Pending::new(input, at, capture)).await;
        if let Some((at, on_display)) = at.zip(on_display) {
            self.pointed = Some((Instant::now() + POINTER_SHOWING, at, on_display));
        }
        true
    }

    async fn let_go(&mut self, _: &mut Arc<Frames>) {
        if let Some(hands) = self.linked().and_then(|linked| linked.hands.as_ref()) {
            hands.let_go().await;
        }
    }

    async fn listen(&mut self, _: bool, _: Option<WindowId>) {}

    async fn holds(&mut self, _: WindowId) -> bool {
        false
    }

    async fn copies(&mut self, reading: Option<u64>) {
        if let Some(clipboard) = self.linked().and_then(|linked| linked.clipboard.as_ref()) {
            clipboard.follow(reading);
        }
    }

    async fn put(&mut self, text: String) -> bool {
        let Some(linked) = self.linked().filter(|linked| linked.hands.is_some()) else {
            return false;
        };
        match &linked.clipboard {
            Some(clipboard) => clipboard.put(text).await,
            None => false,
        }
    }

    fn notice(&mut self, notice: Option<Notice>) {
        self.watched = notice.is_some();
        self.tray.show(notice);
    }

    fn ask(&mut self) {
        let access = self.access();
        let Some(portal) = self.portal.clone() else {
            return;
        };
        if access.screen && access.input {
            return;
        }
        self.begin(
            async move { portal.preauthorize().await },
            |desktop, done| {
                if done {
                    desktop.preauthorized = true;
                    desktop.share();
                } else {
                    desktop.start_sharing(None, ASK_LIMIT, true);
                }
            },
        );
    }

    async fn end(&mut self) {
        self.sharing = Sharing::Off;
        self.tray.end().await;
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

fn area(shared: &Shared) -> Area {
    (
        shared.x.round() as i64,
        shared.y.round() as i64,
        shared.width.round() as i64,
        shared.height.round() as i64,
    )
}
