use std::{
    collections::{HashMap, HashSet, hash_map::RandomState},
    mem::DropGuard,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use super::DesktopReply as Reply;
use ::desktop::{
    Action, Client, Effect, Failure, Observation, Open, Operation, Outcome, Rect, VERSION, Window,
};
use kodosi_os::{ipc::Stream, process::Identity};
use screen::{Binding, Listing, link::Window as Source};
use tokio::{
    sync::{Mutex as AsyncMutex, watch},
    time::{Instant, timeout},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    DesktopActivity as Activity, DesktopComputer, DesktopIntent as Intent, DesktopMarker as Marker,
    DesktopPhase as Phase, DesktopState as State, DesktopTool as Tool, DesktopWindow,
};
use crate::{
    canvas::{CanvasAnswer, PipeEnds, pipe, screen::ScreenHost},
    local_host,
    network::BackendClient,
    text::Text,
};

mod live;
mod remote;
mod targets;
pub(crate) use remote::{Listener, WindowLink};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Caller {
    Local(Identity),
    Peer,
    Takeover,
}

enum Writer<'a> {
    Agent(Caller),
    Live(&'a Viewer, u64),
}

impl Caller {
    fn live(self) -> bool {
        match self {
            Self::Local(program) => program.live(),
            Self::Peer | Self::Takeover => true,
        }
    }
}

const IDLE: Duration = Duration::from_mins(5);
const TOTAL: Duration = Duration::from_secs(3600);
const REQUESTS: usize = 4096;
const CALL: Duration = Duration::from_secs(10);
const HANDOFF_FRESH: Duration = Duration::from_secs(3);

fn window_caption(source: &Source) -> String {
    let app = source.app.trim();
    let title = source.title.trim();
    let caption = if title.is_empty() {
        app.to_owned()
    } else if app.is_empty() || title == app || title.starts_with(&format!("{app} ")) {
        title.to_owned()
    } else {
        format!("{app} - {title}")
    };
    caption
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect()
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
pub(crate) enum Viewer {
    Local,
    Remote {
        connection: Uuid,
        device: String,
        lifetime: CancellationToken,
    },
}

impl Viewer {
    fn live(&self) -> bool {
        match self {
            Self::Local => true,
            Self::Remote { lifetime, .. } => !lifetime.is_cancelled(),
        }
    }

    fn may_change(
        phase: Phase,
        owner: Option<&Viewer>,
        next: Phase,
        viewer: Option<&Viewer>,
    ) -> bool {
        match next {
            Phase::Human => match viewer {
                Some(Viewer::Local) => {
                    matches!(
                        phase,
                        Phase::Agent
                            | Phase::Live
                            | Phase::Paused
                            | Phase::Starting
                            | Phase::Pausing
                    ) || phase == Phase::Human && !matches!(owner, Some(Viewer::Local))
                }
                Some(Viewer::Remote { .. }) => {
                    matches!(phase, Phase::Agent | Phase::Live | Phase::Paused)
                        && viewer.is_some_and(|v| owner.is_none_or(|holder| holder.same(v)))
                }
                None => false,
            },
            Phase::Paused => {
                viewer.is_none()
                    && (matches!(phase, Phase::Agent | Phase::Live)
                        || phase == Phase::Human && !matches!(owner, Some(Viewer::Local)))
            }
            Phase::Agent => {
                matches!(phase, Phase::Human | Phase::Live | Phase::Paused)
                    && viewer.is_some_and(|v| owner.is_none_or(|holder| holder.same(v)))
            }
            Phase::Live => {
                matches!(phase, Phase::Agent | Phase::Paused | Phase::Human)
                    && viewer.is_some_and(|v| owner.is_none_or(|holder| holder.same(v)))
            }
            _ => false,
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local, Self::Local) => true,
            (
                Self::Remote {
                    connection, device, ..
                },
                Self::Remote {
                    connection: id,
                    device: peer,
                    ..
                },
            ) => connection == id && device == peer && self.live() && other.live(),
            _ => false,
        }
    }

    fn seat(&self) -> Option<String> {
        match self {
            Self::Local => None,
            Self::Remote { connection, .. } => Some(connection.to_string()),
        }
    }

    fn present(&self, watchers: &[(String, String)]) -> bool {
        self.live()
            && self
                .seat()
                .is_none_or(|seat| watchers.iter().any(|(id, _)| *id == seat))
    }
}

#[derive(Clone)]
pub(crate) struct Desktop(Arc<Host>);

struct Host {
    root: PathBuf,
    screen: ScreenHost,
    run: Mutex<Option<WindowRun>>,
    transitions: AsyncMutex<()>,
    worker: AsyncMutex<Option<Client<Stream>>>,
    network: OnceLock<BackendClient>,
    computers: Mutex<Vec<DesktopComputer>>,
    keys: RandomState,
}

#[derive(Clone)]
pub(crate) struct Session {
    host: Desktop,
    channel: Arc<Channel>,
}

struct Channel {
    origin: Option<remote::Origin>,
    live: live::DecisionsContext,
    closed: AtomicBool,
    shared: watch::Sender<bool>,
    revision: watch::Sender<Option<u64>>,
    next_revision: AtomicU64,
    ended: Mutex<Option<&'static str>>,
}

struct Target {
    process: Identity,
    app: Option<Identity>,
    binding: Binding,
}

struct WindowStream {
    screen: screen::Pipe,
    markers: watch::Receiver<Option<Marker>>,
}

impl pipe::Viewed for WindowStream {
    async fn send(&self, message: Vec<u8>) -> bool {
        self.screen.send(&message).await.is_ok()
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        tokio::select! {
            changed = self.markers.changed() => {
                changed.ok()?;
                let marker = self.markers.borrow_and_update();
                Some(stream::viewer::json(&serde_json::json!({"windowMark": *marker})).to_vec())
            }
            message = self.screen.receive() => message.map(Into::into),
        }
    }
}

impl Target {
    fn source(&self) -> Option<Source> {
        let listing = &self.binding.listing.current;
        if listing.has_changed().is_err()
            || !self.process.live()
            || self.app.is_some_and(|app| !app.live())
        {
            return None;
        }
        let catalog = listing.borrow();
        if !catalog.access.screen || !catalog.access.input || catalog.away.is_some() {
            return None;
        }
        catalog
            .windows
            .iter()
            .find(|s| s.identity() == self.binding.target)
            .cloned()
    }
}

struct WindowRun {
    channel: Arc<Channel>,
    program: Caller,
    route: Option<remote::Route>,
    state: State,
    id: String,
    created: Instant,
    active: Instant,
    target: Option<Target>,
    owner: Option<Viewer>,
    cancellation: CancellationToken,
    inflight: bool,
    ledger: HashSet<String>,
    controls: HashMap<String, Option<Rect>>,
    live_controls: Option<live::Proposal>,
    handoff: Option<(Instant, Observation)>,
    markers: watch::Sender<Option<Marker>>,
    geometry: Option<Geometry>,
    image: Option<(String, u32, u32)>,
    stopped: CancellationToken,
}

type Geometry = (f64, f64, f64, f64, f64);
fn geometry(source: &Source) -> Geometry {
    (
        source.x,
        source.y,
        source.width,
        source.height,
        source.scale,
    )
}

impl WindowRun {
    // The first press and its release must carry the same stamp even when
    // the viewer receives the new writer state between those two events.
    fn input_generation(&self, viewer: &Viewer) -> Option<u64> {
        if self.owner.as_ref().is_some_and(|owner| !owner.same(viewer)) {
            return None;
        }
        match self.state.phase {
            Phase::Human | Phase::Pausing if self.owner.is_some() => Some(self.state.generation),
            Phase::Agent | Phase::Live | Phase::Paused => self.state.generation.checked_add(1),
            _ => None,
        }
    }

    fn new(channel: &Arc<Channel>, program: Caller, id: Uuid) -> Self {
        let id = id.to_string();
        let now = Instant::now();
        Self {
            channel: Arc::clone(channel),
            program,
            route: None,
            state: State {
                phase: Phase::Starting,
                generation: 1,
                run: Some(id.clone()),
                ..State::default()
            },
            id,
            created: now,
            active: now,
            target: None,
            owner: None,
            cancellation: CancellationToken::new(),
            inflight: false,
            ledger: HashSet::new(),
            controls: HashMap::new(),
            live_controls: None,
            handoff: None,
            markers: watch::channel(None).0,
            geometry: None,
            image: None,
            stopped: CancellationToken::new(),
        }
    }

    fn changed(&self) {
        self.markers.send_if_modified(|previous| {
            if *previous == self.state.marker {
                return false;
            }
            previous.clone_from(&self.state.marker);
            true
        });
        self.channel.changed();
    }

    fn expired(&self) -> bool {
        !self.program.live()
            || self
                .channel
                .origin
                .as_ref()
                .is_some_and(|origin| origin.ended.is_cancelled())
            || self.created.elapsed() >= TOTAL
            || self.active.elapsed() >= IDLE
    }

    fn retire(&mut self, phase: Phase) {
        self.cancellation.cancel();
        self.channel.live.clear();
        self.state.generation += 1;
        self.state.phase = phase;
        self.state.activity = None;
        self.state.result = None;
        self.owner = None;
        self.state.driver = None;
        self.clear_view();
        self.changed();
    }

    fn clear_view(&mut self) {
        self.controls.clear();
        self.live_controls = None;
        self.handoff = None;
        self.image = None;
        self.geometry = None;
        self.state.marker = None;
    }

    fn invalidate(&mut self) {
        self.channel.live.clear();
        self.clear_view();
        if self.state.phase == Phase::Agent && !self.inflight {
            self.state.activity = None;
            self.state.result = Some("stale_view".into());
        }
        self.changed();
    }

    fn remember(&mut self, observed: &Observation, source: &Source) {
        self.controls = observed
            .controls
            .iter()
            .map(|c| (c.reference.clone(), c.frame))
            .collect();
        self.image = observed
            .image
            .as_ref()
            .map(|image| (observed.view.clone(), image.width, image.height));
        self.geometry = Some(geometry(source));
    }

    fn presence(&mut self, watchers: &[(String, String)]) -> bool {
        let writer = self.owner.as_ref().and_then(Viewer::seat);
        let mut driver = None;
        let watching: Vec<_> = watchers
            .iter()
            .filter_map(|(id, name)| {
                let name: String = name.chars().filter(|c| !c.is_control()).take(96).collect();
                if name.trim().is_empty() {
                    return None;
                }
                if writer.as_ref() == Some(id) {
                    driver = Some(name.clone());
                }
                Some(name)
            })
            .collect();
        let changed = self.state.watching != watching || self.state.driver != driver;
        self.state.watching = watching;
        self.state.driver = driver;
        changed
    }

    fn marker(
        &self,
        op: &Operation,
        source: &Source,
        action: Activity,
    ) -> Result<Option<Marker>, &'static str> {
        let frame = match op {
            Operation::Act { control, .. } => {
                if self.geometry != Some(geometry(source)) {
                    return Err("stale_view");
                }
                let Some(frame) = self.controls.get(control).ok_or("stale_view")? else {
                    return Ok(None);
                };
                *frame
            }
            Operation::ClickAt { view, at } | Operation::Drag { view, from: at, .. } => {
                let Some((basis, width, height)) = &self.image else {
                    return Err("stale_view");
                };
                if view != basis
                    || self.geometry != Some(geometry(source))
                    || at.x >= *width
                    || at.y >= *height
                    || matches!(op, Operation::Drag { to, .. } if to.x >= *width || to.y >= *height)
                {
                    return Err("stale_view");
                }
                Rect {
                    x: source.x + f64::from(at.x) * source.width / f64::from(*width),
                    y: source.y + f64::from(at.y) * source.height / f64::from(*height),
                    width: 1.0,
                    height: 1.0,
                }
            }
            _ => return Ok(None),
        };
        let part = |v: f64, size: f64| (10000.0 * v / size).round().clamp(0.0, 10000.0) as u32;
        // UI Automation reports physical screen pixels; other frames use window points.
        let scale = if cfg!(windows) && matches!(op, Operation::Act { .. }) {
            source.scale
        } else {
            1.0
        };
        let width = source.width * scale;
        let height = source.height * scale;
        let x = part(frame.x - source.x, width);
        let y = part(frame.y - source.y, height);
        let width = part(frame.x - source.x + frame.width, width).saturating_sub(x);
        let height = part(frame.y - source.y + frame.height, height).saturating_sub(y);
        Ok((width > 0 && height > 0).then(|| Marker {
            x,
            y,
            width,
            height,
            action,
            step: u32::try_from(self.ledger.len() + 1).unwrap_or_default(),
            note: match op {
                Operation::Act {
                    change: Action::Point { note },
                    ..
                } => note.clone(),
                _ => None,
            },
            verified: false,
        }))
    }
}

impl Channel {
    fn changed(&self) {
        let revision = self.next_revision.fetch_add(1, Ordering::Relaxed);
        self.revision.send_replace(Some(revision));
    }
}

impl Desktop {
    pub(crate) fn busy(&self) -> bool {
        lock(&self.0.run).is_some()
    }

    pub(crate) fn new(root: &Path, screen: ScreenHost) -> Self {
        Self(Arc::new(Host {
            root: root.to_owned(),
            screen,
            run: Mutex::new(None),
            transitions: AsyncMutex::new(()),
            worker: AsyncMutex::new(None),
            network: OnceLock::new(),
            computers: Mutex::default(),
            keys: RandomState::new(),
        }))
    }

    pub(crate) fn session(&self) -> Session {
        self.channel(None)
    }

    fn channel(&self, origin: Option<remote::Origin>) -> Session {
        Session {
            host: self.clone(),
            channel: Arc::new(Channel {
                origin,
                live: live::DecisionsContext::default(),
                closed: AtomicBool::new(false),
                shared: watch::channel(false).0,
                revision: watch::channel(None).0,
                next_revision: AtomicU64::new(1),
                ended: Mutex::new(None),
            }),
        }
    }

    pub(crate) fn revoke(&self) -> Option<CancellationToken> {
        let channel = lock(&self.0.run).as_ref().map(|r| Arc::clone(&r.channel))?;
        Session {
            host: self.clone(),
            channel,
        }
        .stop(None, "refused")
    }

    async fn drain(&self) -> bool {
        match self.0.worker.lock().await.take() {
            Some(client) => client.stop().await,
            None => true,
        }
    }
}

impl Session {
    pub(crate) fn subscribe(&self) -> watch::Receiver<Option<u64>> {
        self.channel.revision.subscribe()
    }

    fn same(&self, run: &WindowRun) -> bool {
        Arc::ptr_eq(&run.channel, &self.channel)
    }

    fn shared(&self) -> bool {
        *self.channel.shared.borrow()
    }
    pub(crate) fn sharing(&self) -> watch::Receiver<bool> {
        self.channel.shared.subscribe()
    }
    fn closed(&self) -> bool {
        self.channel.closed.load(Ordering::Acquire)
    }
    fn watchable(&self) -> bool {
        self.host.0.screen.can_watch()
    }

    pub(crate) fn set_shared(&self, shared: bool) {
        if self
            .channel
            .shared
            .send_if_modified(|value| std::mem::replace(value, shared) != shared)
            && shared
        {
            self.channel.live.clear();
            self.stop(None, "refused");
        }
    }

    pub(crate) fn close(&self) {
        self.channel.closed.store(true, Ordering::Release);
        self.stop(None, "refused");
    }

    fn state(&self, viewer: &Viewer) -> State {
        let held = lock(&self.host.0.run);
        self.visible(held.as_ref(), viewer)
    }

    fn visible(&self, held: Option<&WindowRun>, viewer: &Viewer) -> State {
        let watchable = self.watchable();
        let mut state = match held {
            Some(run) if self.same(run) => {
                if let Some(route) = &run.route {
                    return route.visible(viewer, run);
                }
                let mut state = run.state.clone();
                state.revision = *self.channel.revision.borrow();
                state.mine = run.owner.as_ref().is_some_and(|owner| owner.same(viewer));
                if matches!(viewer, Viewer::Local) || watchable {
                    state.input_generation = run.input_generation(viewer);
                    state.can_resume = run.program != Caller::Takeover
                        && Viewer::may_change(
                            state.phase,
                            run.owner.as_ref(),
                            Phase::Agent,
                            Some(viewer),
                        );
                }
                if cfg!(target_os = "macos") && matches!(viewer, Viewer::Local) {
                    state.local_window = run.target.as_ref().map(|t| t.binding.target.id);
                }
                if !matches!(viewer, Viewer::Local) {
                    state.marker = None;
                }
                state
            }
            Some(_) => State {
                result: Some("busy".into()),
                ..State::default()
            },
            None => State {
                result: lock(&self.channel.ended).map(str::to_owned),
                ..State::default()
            },
        };
        state.watchable = watchable;
        state
    }

    async fn native_owner(&self, viewer: Viewer, intent: Intent) -> CanvasAnswer {
        let remote = matches!(viewer, Viewer::Remote { .. });
        let answer = if self.closed() || !viewer.live() || !intent.valid() {
            Err("refused")
        } else if remote
            && !self.watchable()
            && !matches!(intent, Intent::State {} | Intent::Stop { .. })
        {
            Err("sharing_off")
        } else {
            match intent {
                Intent::State {} => Ok(()),
                Intent::LiveReady {} | Intent::LiveChoose { .. } | Intent::LiveWindow { .. } => {
                    Err("refused")
                }
                Intent::LiveStart { run, generation } => {
                    self.change(&run, generation, Phase::Live, Some(viewer.clone()))
                        .await
                }
                Intent::LiveRead {
                    run,
                    generation,
                    words,
                    previous,
                } => {
                    match self
                        .live_read(
                            &viewer,
                            &run,
                            generation,
                            words.as_deref(),
                            previous.as_ref(),
                        )
                        .await
                    {
                        Ok(state) => return CanvasAnswer::Desktop { state },
                        Err(code) => Err(code),
                    }
                }
                Intent::LiveAct {
                    run,
                    generation,
                    reference,
                } => self.live_act(&viewer, &run, generation, reference).await,
                Intent::Stop { run } => {
                    if let Some(stopped) = self.stop(Some(&run), "stopped") {
                        stopped.cancelled().await;
                    }
                    Ok(())
                }
                Intent::Resume { run, generation } => {
                    self.change(&run, generation, Phase::Agent, Some(viewer.clone()))
                        .await
                }
            }
        };
        let mut state = if viewer.live() {
            self.state(&viewer)
        } else {
            State::default()
        };
        if let Err(code) = answer {
            state.result = Some(code.to_owned());
        }
        CanvasAnswer::Desktop { state }
    }

    async fn begin(
        &self,
        binding: &Binding,
        generation: u64,
        cancel: CancellationToken,
        refresh: bool,
        director: Option<Viewer>,
    ) -> Result<(), &'static str> {
        binding
            .fence(generation, None)
            .await
            .map_err(|_| "target_gone")?;
        let open = Open {
            version: VERSION,
            window: Window {
                pid: binding.target.pid,
                id: binding.target.native,
            },
            generation: Uuid::now_v7().simple().to_string(),
            directed: director.is_some(),
        };
        let start = async {
            let (stream, app) = local_host::desktop::connect(
                &self.host.0.root,
                #[cfg(target_os = "linux")]
                binding.listing.login.as_deref().ok_or("unsupported")?,
            )
            .await
            .ok_or("unsupported")?;
            {
                let mut held = lock(&self.host.0.run);
                let target = held
                    .as_mut()
                    .filter(|r| {
                        self.same(r) && !cancel.is_cancelled() && r.state.generation == generation
                    })
                    .and_then(|r| r.target.as_mut())
                    .ok_or("refused")?;
                if target.app.is_some_and(|original| original != app)
                    || target.process == app
                    || target.source().is_none()
                {
                    return Err("refused");
                }
                target.app = Some(app);
            }
            let mut client = Client::open(stream, open)
                .await
                .map_err(|code| match code {
                    Failure::Refused => "permission_required",
                    Failure::TargetGone => "target_gone",
                    _ => "unsupported",
                })?;
            let fresh = if refresh {
                match client
                    .call(Operation::Inspect {
                        find: None,
                        image: false,
                    })
                    .await
                {
                    Ok(Outcome::Observed { observation }) => Some(observation),
                    Ok(Outcome::Failed {
                        code: Failure::TargetGone,
                    }) => return Err("target_gone"),
                    _ => return Err("refused"),
                }
            } else {
                None
            };
            Ok((client, fresh))
        };
        let (client, fresh) = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err("refused"),
            result = timeout(CALL,start) => result.map_err(|_|"unsupported")??,
        };
        *self.host.0.worker.lock().await = Some(client);
        let mut held = lock(&self.host.0.run);
        let run = held
            .as_mut()
            .filter(|r| self.same(r) && r.state.generation == generation && !cancel.is_cancelled())
            .ok_or("refused")?;
        let source = run
            .target
            .as_ref()
            .and_then(Target::source)
            .ok_or("target_gone")?;
        if run.expired() {
            return Err("target_gone");
        }
        if let Some(owner) = director {
            if !owner.present(&binding.listing.current.borrow().watchers) || self.shared() {
                return Err("refused");
            }
            run.state.phase = Phase::Live;
            run.owner = Some(owner);
        } else {
            run.state.phase = Phase::Agent;
        }
        if let Some(observation) = fresh {
            run.remember(&observation, &source);
            run.handoff = Some((Instant::now(), observation));
            run.state.activity = Some(Activity::Inspect);
            run.state.result = Some("observed".into());
        }
        run.changed();
        Ok(())
    }

    fn monitor(&self, id: &str, binding: &Binding) {
        let session = self.clone();
        let id = id.to_owned();
        let mut catalog = binding.listing.current.clone();
        let (mut interruption, mut physical) = {
            let current = catalog.borrow_and_update();
            (current.interruption, current.physical)
        };
        let mut watchable = self.host.0.screen.watchable();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut checked = Instant::now();
            loop {
                tokio::select! {
                    result = catalog.changed() => if result.is_err() {
                        let reason = if catalog.borrow().stopped { "stopped" } else { "target_gone" };
                        session.stop(Some(&id),reason);
                        break
                    },
                    result = watchable.changed() => if result.is_err() { session.stop(Some(&id),"refused"); break },
                    _ = tick.tick() => {}
                }
                let (interrupted, local, obstructed, last_input, watchers, stopped) = {
                    let current = catalog.borrow_and_update();
                    (
                        current.interruption,
                        current.physical,
                        current.obstructed,
                        current.last_input,
                        current.watchers.clone(),
                        current.stopped,
                    )
                };
                if stopped {
                    session.stop(Some(&id), "stopped");
                    break;
                }
                let touched = local != physical;
                physical = local;
                let pause = {
                    let mut held = lock(&session.host.0.run);
                    let Some(run) = held.as_mut().filter(|r| {
                        session.same(r) && r.id == id && r.state.phase != Phase::Stopping
                    }) else {
                        break;
                    };
                    let Some(target) = &run.target else { break };
                    let source = target.source();
                    if run.state.phase == Phase::Human
                        && let Some(at) = last_input
                    {
                        run.active = run.active.max(at.into());
                    }
                    let watchable = session.watchable();
                    if run.expired()
                        || source.is_none()
                        || run.program == Caller::Peer && !watchable
                    {
                        drop(held);
                        session.stop(
                            Some(&id),
                            if source.is_none() {
                                "target_gone"
                            } else {
                                "refused"
                            },
                        );
                        break;
                    }
                    if run.presence(&watchers) || run.state.watchable != watchable {
                        run.state.watchable = watchable;
                        run.changed();
                    }
                    if run
                        .handoff
                        .as_ref()
                        .is_some_and(|(at, _)| at.elapsed() > HANDOFF_FRESH)
                    {
                        run.handoff = None;
                    }
                    if run
                        .live_controls
                        .as_ref()
                        .is_some_and(live::Proposal::expired)
                    {
                        run.live_controls = None;
                        run.channel.live.clear();
                    }
                    if run.geometry.is_some() && source.as_ref().map(geometry) != run.geometry {
                        run.invalidate();
                    }
                    let lost = run.owner.as_ref().is_some_and(|v| {
                        !v.present(&watchers) || !watchable && matches!(v, Viewer::Remote { .. })
                    });
                    if interrupted != interruption
                        && matches!(run.state.phase, Phase::Human | Phase::Live)
                        && matches!(run.owner, Some(Viewer::Local))
                    {
                        if run.state.phase == Phase::Live {
                            run.channel.live.clear();
                            run.clear_view();
                            run.state.result = Some("interrupted".into());
                            run.changed();
                        }
                        run.active = Instant::now();
                        interruption = interrupted;
                    }
                    let pause = lost || interrupted != interruption;
                    if !pause
                        && run.state.phase == Phase::Agent
                        && !run.inflight
                        && run.geometry.is_some()
                    {
                        let interval = match run.active.elapsed().as_secs() {
                            0..=10 => 1,
                            11..=60 => 2,
                            _ => 5,
                        };
                        if checked.max(run.active).elapsed() >= Duration::from_secs(interval) {
                            checked = Instant::now();
                            session.check_view(run);
                        }
                    }
                    pause.then_some(run.state.generation)
                };
                interruption = interrupted;
                if let Some(epoch) = pause {
                    session.interrupt(&id, epoch, touched, obstructed).await;
                }
            }
        });
    }

    // Never queue idle work behind an action or hold up physical interruption.
    // Checks don't spend a user request, renew the grant, or publish unchanged views.
    fn check_view(&self, run: &WindowRun) {
        let session = self.clone();
        let id = run.id.clone();
        let generation = run.state.generation;
        let cancel = run.cancellation.clone();
        tokio::spawn(async move {
            let Ok(mut worker) = session.host.0.worker.try_lock() else {
                return;
            };
            let Some(client) = worker.as_mut() else {
                return;
            };
            if cancel.is_cancelled()
                || !lock(&session.host.0.run).as_ref().is_some_and(|r| {
                    r.id == id && !r.inflight && r.geometry.is_some() && !r.expired()
                })
            {
                return;
            }
            let result = tokio::select! {
                biased;
                () = cancel.cancelled() => return,
                result = timeout(CALL, client.check()) => result.unwrap_or(Err(Failure::OutcomeUnknown)),
            };
            match result {
                Ok(()) => {}
                Err(Failure::StaleView) => {
                    let mut held = lock(&session.host.0.run);
                    if let Some(run) = held
                        .as_mut()
                        .filter(|r| r.id == id && !cancel.is_cancelled() && r.geometry.is_some())
                    {
                        run.invalidate();
                    }
                }
                Err(Failure::TargetGone) => session.stop_transition(&id, generation, "target_gone"),
                Err(_) => session.stop_transition(&id, generation, "outcome_unknown"),
            }
        });
    }

    async fn interrupt(&self, id: &str, epoch: u64, physical: bool, obstructed: bool) {
        if physical {
            if self.channel.origin.is_some() {
                // The person at a routed destination has no session UI to hand control back.
                // Never give that decision to a spectator on the originating computer.
                self.stop(Some(id), "stopped");
            } else {
                let _ = self
                    .change(id, epoch, Phase::Human, Some(Viewer::Local))
                    .await;
            }
        } else if self.change(id, epoch, Phase::Paused, None).await.is_ok() && obstructed {
            let mut held = lock(&self.host.0.run);
            if let Some(run) = held.as_mut().filter(|r| {
                self.same(r)
                    && r.id == id
                    && r.state.phase == Phase::Paused
                    && r.state.generation == epoch + 1
            }) {
                run.state.result = Some("obstructed".into());
                run.changed();
            }
        }
    }

    async fn change(
        &self,
        id: &str,
        epoch: u64,
        next: Phase,
        viewer: Option<Viewer>,
    ) -> Result<(), &'static str> {
        let (binding, generation) = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| self.same(r) && r.id == id && r.state.generation == epoch)
                .ok_or("stale_view")?;
            if !Viewer::may_change(run.state.phase, run.owner.as_ref(), next, viewer.as_ref())
                || run.expired()
                || self.closed()
                || self.shared()
                || next == Phase::Agent && run.program == Caller::Takeover
                || viewer.as_ref().is_some_and(|v| !v.live())
            {
                return Err("refused");
            }
            let binding = run.target.as_ref().ok_or("target_gone")?.binding.clone();
            if matches!(next, Phase::Human | Phase::Live)
                && let Some(viewer) = &viewer
                && !viewer.present(&binding.listing.current.borrow().watchers)
            {
                return Err("stale_view");
            }
            run.retire(Phase::Pausing);
            if next == Phase::Human {
                run.owner.clone_from(&viewer);
            }
            (binding, run.state.generation)
        };
        let abandoned = DropGuard::new((), |()| {
            self.stop_transition(id, generation, "outcome_unknown");
        });
        let _transition = self.host.0.transitions.lock().await;
        if !self.host.drain().await {
            self.stop(Some(id), "outcome_unknown");
            return Err("outcome_unknown");
        }
        let cancel = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| r.id == id && r.state.generation == generation)
                .ok_or("refused")?;
            run.cancellation = CancellationToken::new();
            run.inflight = false;
            run.active = Instant::now();
            run.cancellation.clone()
        };
        if matches!(next, Phase::Agent | Phase::Live) {
            let result = self
                .begin(
                    &binding,
                    generation,
                    cancel,
                    next == Phase::Agent,
                    if next == Phase::Live { viewer } else { None },
                )
                .await;
            DropGuard::dismiss(abandoned);
            if let Err(code) = result {
                self.stop_transition(id, generation, code);
            }
            return result;
        }
        let writer = viewer
            .as_ref()
            .filter(|_| next == Phase::Human)
            .and_then(Viewer::seat);
        if binding.fence(generation, writer).await.is_err() {
            self.stop(Some(id), "outcome_unknown");
            return Err("outcome_unknown");
        }
        let mut held = lock(&self.host.0.run);
        let run = held
            .as_mut()
            .filter(|r| {
                r.id == id && !cancel.is_cancelled() && viewer.as_ref().is_none_or(Viewer::live)
            })
            .ok_or("refused")?;
        run.owner = viewer;
        run.state.phase = next;
        run.presence(&binding.listing.current.borrow().watchers);
        run.changed();
        DropGuard::dismiss(abandoned);
        Ok(())
    }

    fn stop(&self, id: Option<&str>, reason: &'static str) -> Option<CancellationToken> {
        self.stop_at(id, None, reason)
    }

    // Physical input can supersede a slow open. The cancelled opener never owns the new turn.
    fn stop_transition(&self, id: &str, generation: u64, reason: &'static str) {
        self.stop_at(Some(id), Some(generation), reason);
    }

    fn stop_at(
        &self,
        id: Option<&str>,
        generation: Option<u64>,
        reason: &'static str,
    ) -> Option<CancellationToken> {
        let mut held = lock(&self.host.0.run);
        let run = held.as_mut().filter(|r| {
            self.same(r)
                && id.is_none_or(|id| id == r.id)
                && generation.is_none_or(|g| g == r.state.generation)
        })?;
        let stopped = run.stopped.clone();
        if run.state.phase == Phase::Stopping && run.route.is_none() {
            return Some(stopped);
        }
        run.retire(Phase::Stopping);
        if let Some(route) = run.route.take() {
            route.end();
        }
        let binding = run.target.as_ref().map(|t| t.binding.clone());
        let host = self.host.clone();
        tokio::spawn(async move {
            let _transition = host.0.transitions.lock().await;
            let drained = host.drain().await;
            let released = match binding {
                Some(binding) => binding.end().await.is_ok(),
                None => true,
            };
            let mut held = lock(&host.0.run);
            if let Some(run) = held.take() {
                *lock(&run.channel.ended) = Some(
                    if drained && (released || matches!(reason, "target_gone" | "stopped")) {
                        reason
                    } else {
                        "outcome_unknown"
                    },
                );
                run.channel.revision.send_replace(None);
                run.stopped.cancel();
            }
        });
        Some(stopped)
    }

    pub(crate) async fn watch(
        &self,
        owner: Viewer,
        person: String,
        name: String,
    ) -> Result<PipeEnds, Text> {
        if let Some(route) = self.route() {
            let Some(network) = self.host.0.network.get() else {
                return Err(Text::plain("This window is not available."));
            };
            return route.watch(network, &owner, name).await;
        }
        self.native_watch(owner, person, name).await
    }

    async fn native_watch(
        &self,
        owner: Viewer,
        person: String,
        name: String,
    ) -> Result<PipeEnds, Text> {
        let unavailable = || Text::plain("This window is not available.");
        let viewer = owner.seat().ok_or_else(unavailable)?;
        let (id, binding, mut markers) = {
            let held = lock(&self.host.0.run);
            let run = held
                .as_ref()
                .filter(|r| {
                    self.same(r)
                        && !r.expired()
                        && !matches!(r.state.phase, Phase::Stopping | Phase::Starting)
                })
                .ok_or_else(unavailable)?;
            (
                run.id.clone(),
                run.target.as_ref().ok_or_else(unavailable)?.binding.clone(),
                run.markers.subscribe(),
            )
        };
        if !self.watchable() || !owner.live() || self.closed() || self.shared() {
            return Err(unavailable());
        }
        let session = self.clone();
        let writer = owner.clone();
        let stream = binding
            .watch(
                screen::Viewer {
                    id: viewer,
                    person,
                    name,
                    local: false,
                },
                move |generation| session.intervene(&id, &writer, generation),
            )
            .await
            .map_err(|_| unavailable())?;
        if !owner.live() || self.closed() || self.shared() {
            return Err(unavailable());
        }
        markers.mark_changed();
        Ok(pipe::carry(WindowStream {
            screen: stream,
            markers,
        }))
    }

    fn intervene(&self, id: &str, viewer: &Viewer, generation: u64) -> bool {
        if !viewer.live() || self.shared() || self.closed() || !self.watchable() {
            return false;
        }
        let held = lock(&self.host.0.run);
        let Some(run) = held.as_ref().filter(|run| {
            self.same(run)
                && run.id == id
                && run.input_generation(viewer) == Some(generation)
                && matches!(run.state.phase, Phase::Agent | Phase::Paused | Phase::Live)
        }) else {
            return false;
        };
        let session = self.clone();
        let id = run.id.clone();
        let current = run.state.generation;
        let viewer = viewer.clone();
        tokio::spawn(async move {
            let _ = session
                .change(&id, current, Phase::Human, Some(viewer))
                .await;
        });
        true
    }

    pub(crate) async fn tool(&self, program: Identity, request: &str, tool: Tool) -> CanvasAnswer {
        let result = match self.use_tool(Caller::Local(program), request, tool).await {
            Ok(value) => value,
            Err(code) => Reply::Failed {
                code: code.into(),
                message: None,
            },
        };
        CanvasAnswer::DesktopTool { result }
    }

    async fn execute(
        &self,
        writer: Writer<'_>,
        request: &str,
        expected: &str,
        op: Operation,
    ) -> Result<Reply, &'static str> {
        let activity = match &op {
            Operation::Inspect { .. } => Activity::Inspect,
            Operation::Wait { .. } => Activity::Wait,
            Operation::Act { change, .. } => match change {
                Action::Point { .. } => Activity::Point,
                Action::Click { .. } => Activity::Click,
                Action::Set { .. } => Activity::Set,
                Action::Press { .. } => Activity::Press,
                Action::Type { .. } => Activity::Type,
                Action::Scroll { .. } => Activity::Scroll,
            },
            Operation::ClickAt { .. } => Activity::Click,
            Operation::Drag { .. } => Activity::Drag,
            Operation::Stop {} => return Err("refused"),
        };
        let mutating = !matches!(
            activity,
            Activity::Inspect | Activity::Wait | Activity::Point
        );
        let deadline = match op {
            Operation::Wait { seconds, .. } => CALL + Duration::from_secs(u64::from(seconds)),
            _ => CALL,
        };
        let (id, cancel, source, point) = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| self.same(r) && r.id == expected)
                .ok_or("refused")?;
            if self.closed() || self.shared() {
                return Err("refused");
            }
            if run.cancellation.is_cancelled() {
                return Err("paused");
            }
            match writer {
                Writer::Agent(program) => {
                    if run.state.phase != Phase::Agent {
                        return Err("paused");
                    }
                    if run.program != program || !program.live() {
                        return Err("refused");
                    }
                }
                Writer::Live(viewer, generation) => {
                    if !run.live_owner(viewer, generation) {
                        return Err("paused");
                    }
                }
            }
            if run.expired() || run.ledger.len() >= REQUESTS {
                let id = run.id.clone();
                drop(held);
                self.stop(Some(&id), "refused");
                return Err("refused");
            }
            if run.inflight {
                return Err("busy");
            }
            let source = run
                .target
                .as_ref()
                .and_then(Target::source)
                .ok_or("target_gone")?;
            if matches!(writer, Writer::Live(..)) {
                run.check_live_operation(&op, &source)?;
            }
            let mut marker = run.marker(&op, &source, activity)?;
            if !run.ledger.insert(request.to_owned()) {
                return Err("outcome_unknown");
            }
            if let Some((at, observation)) = run.handoff.take()
                && matches!(
                    op,
                    Operation::Inspect {
                        find: None,
                        image: false
                    }
                )
                && at.elapsed() <= HANDOFF_FRESH
                && run.geometry == Some(geometry(&source))
            {
                return Ok(Reply::Observed { observation });
            }
            let point = if activity == Activity::Point {
                Some(marker.take().ok_or("unsupported")?)
            } else {
                None
            };
            run.inflight = true;
            run.state.activity = Some(activity);
            run.state.marker = marker;
            run.state.result = None;
            run.changed();
            (run.id.clone(), run.cancellation.clone(), source, point)
        };
        let work = async {
            // Live already rebound this point in live_act. Its worker never
            // accepts the agent's private observation requests.
            if point.is_some() && matches!(writer, Writer::Live(..)) {
                return Ok(Outcome::Checked);
            }
            let mut client = self.host.0.worker.lock().await;
            let client = client.as_mut().ok_or(Failure::OutcomeUnknown)?;
            if cancel.is_cancelled() {
                return Err(Failure::Refused);
            }
            if point.is_some() {
                client.check().await.map(|()| Outcome::Checked)
            } else {
                client.call(op).await
            }
        };
        let abandoned = DropGuard::new((), |()| {
            if !cancel.is_cancelled() {
                self.stop(Some(&id), "outcome_unknown");
            }
        });
        let answer = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(if mutating {"outcome_unknown"} else {"paused"}),
            result = timeout(deadline,work) => result.unwrap_or(Err(Failure::OutcomeUnknown)),
        };
        DropGuard::dismiss(abandoned);
        let mut held = lock(&self.host.0.run);
        let Some(run) = held
            .as_mut()
            .filter(|r| r.id == id && !cancel.is_cancelled())
        else {
            return Err(if mutating {
                "outcome_unknown"
            } else {
                "paused"
            });
        };
        run.inflight = false;
        if matches!(writer, Writer::Live(..))
            && run.state.result.as_deref() == Some("interrupted")
            && !matches!(answer, Err(_) | Ok(Outcome::Failed { .. }))
        {
            return Err("interrupted");
        }
        let current = run.target.as_ref().and_then(Target::source);
        if run.expired() || current.is_none() {
            drop(held);
            self.stop(Some(&id), "target_gone");
            return Err(if mutating {
                "outcome_unknown"
            } else {
                "target_gone"
            });
        }
        let marker = run.state.marker.take();
        let same_geometry = current.as_ref().map(geometry) == Some(geometry(&source));
        let result = match answer {
            Ok(Outcome::Checked) if point.is_some() => {
                if !same_geometry || run.geometry != Some(geometry(&source)) {
                    run.invalidate();
                    return Err("stale_view");
                }
                run.state.marker = point;
                run.state.result = Some("pointed".into());
                Reply::Status {
                    state: "pointed".into(),
                    result: None,
                }
            }
            Ok(Outcome::Observed { observation }) => {
                run.remember(&observation, &source);
                run.state.result = Some("observed".into());
                Reply::Observed { observation }
            }
            Ok(Outcome::Applied {
                effect,
                observation,
            }) => {
                run.clear_view();
                if let Some(current) = &observation {
                    run.remember(current, &source);
                }
                let verified = matches!(effect, Effect::Verified | Effect::Unchanged);
                if same_geometry {
                    run.geometry = Some(geometry(&source));
                    run.state.marker = marker.map(|mut m| {
                        m.verified = verified;
                        m
                    });
                }
                let status = match effect {
                    Effect::Verified => "verified",
                    Effect::Unchanged => "unchanged",
                    Effect::NotObserved => "not_observed",
                    Effect::Sent => "sent",
                };
                run.state.result = Some(status.into());
                let delivery = if !mutating || effect == Effect::Unchanged {
                    "none"
                } else {
                    "sent"
                };
                Reply::Applied {
                    delivery: delivery.into(),
                    effect,
                    observation,
                }
            }
            Ok(Outcome::Failed { code }) | Err(code) => {
                let failure = match code {
                    Failure::Busy => "busy",
                    Failure::UserBusy => "user_busy",
                    Failure::StaleView => "stale_view",
                    Failure::Refused => "refused",
                    Failure::TargetGone => "target_gone",
                    Failure::Unsupported => "unsupported",
                    Failure::OutcomeUnknown => "outcome_unknown",
                };
                if code == Failure::UserBusy {
                    run.state.activity = None;
                } else {
                    run.clear_view();
                }
                run.state.result = Some(failure.into());
                run.changed();
                drop(held);
                if matches!(code, Failure::TargetGone | Failure::OutcomeUnknown) {
                    self.stop(Some(&id), failure);
                }
                return Err(failure);
            }
            _ => {
                drop(held);
                self.stop(Some(&id), "outcome_unknown");
                return Err("outcome_unknown");
            }
        };
        run.active = Instant::now();
        run.changed();
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_control_cannot_be_given_away_by_a_spectator() {
        let local = Viewer::Local;
        let phone = Viewer::Remote {
            connection: Uuid::now_v7(),
            device: "phone".into(),
            lifetime: CancellationToken::new(),
        };
        let other = Viewer::Remote {
            connection: Uuid::now_v7(),
            device: "phone".into(),
            lifetime: CancellationToken::new(),
        };
        let watching = [(phone.seat().unwrap(), "Phone".into())];
        assert!(phone.present(&watching));
        assert!(!other.present(&watching));
        assert!(!phone.present(&[]));
        assert!(local.present(&[]));
        for next in [Phase::Human, Phase::Agent, Phase::Paused, Phase::Live] {
            assert!(!Viewer::may_change(
                Phase::Paused,
                Some(&local),
                next,
                Some(&phone)
            ));
            assert!(!Viewer::may_change(
                Phase::Human,
                Some(&local),
                next,
                Some(&phone)
            ));
            assert!(!Viewer::may_change(
                Phase::Human,
                Some(&phone),
                next,
                Some(&other)
            ));
        }
        for phase in [Phase::Starting, Phase::Pausing, Phase::Human] {
            assert!(Viewer::may_change(
                phase,
                Some(&phone),
                Phase::Human,
                Some(&local)
            ));
        }
        assert!(Viewer::may_change(
            Phase::Human,
            Some(&phone),
            Phase::Agent,
            Some(&phone)
        ));
        assert!(Viewer::may_change(
            Phase::Agent,
            None,
            Phase::Live,
            Some(&phone)
        ));
        assert!(Viewer::may_change(
            Phase::Human,
            Some(&phone),
            Phase::Live,
            Some(&phone)
        ));
        assert!(Viewer::may_change(
            Phase::Live,
            Some(&phone),
            Phase::Agent,
            Some(&phone)
        ));
        assert!(Viewer::may_change(
            Phase::Paused,
            None,
            Phase::Human,
            Some(&other)
        ));
        assert!(!Viewer::may_change(
            Phase::Stopping,
            None,
            Phase::Human,
            Some(&local)
        ));
    }
}
