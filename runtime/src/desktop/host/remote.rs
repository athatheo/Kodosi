use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Weak,
};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

use super::*;

const MAX_PENDING: usize = 16;

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(crate) enum WindowLink {
    Control { run: Uuid },
    View { run: Uuid, seat: Uuid, name: String },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum Request {
    Owner { seat: Uuid, intent: Intent },
    Agent { request: String, tool: Tool },
    Leave { seat: Uuid },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum Update {
    Answer {
        id: Uuid,
        value: Box<CanvasAnswer>,
    },
    Changed {
        state: Box<State>,
        seat: Option<Uuid>,
    },
    Ended {
        reason: String,
    },
}

pub(super) struct Origin {
    pub(super) run: Uuid,
    pub(super) ended: CancellationToken,
    device: String,
    viewers: Mutex<HashMap<Uuid, CancellationToken>>,
}

impl Origin {
    fn new(run: Uuid, device: String, ended: CancellationToken) -> Self {
        Self {
            run,
            device,
            ended,
            viewers: Mutex::default(),
        }
    }

    fn viewer(&self, seat: Uuid) -> Option<Viewer> {
        let mut viewers = lock(&self.viewers);
        if seat.is_nil()
            || (!viewers.contains_key(&seat)
                && viewers.len() >= crate::protocol::TERMINAL_VIEWERS_MOST + 1)
        {
            return None;
        }
        Some(Viewer::Remote {
            connection: seat,
            device: self.device.clone(),
            lifetime: viewers
                .entry(seat)
                .or_insert_with(|| self.ended.child_token())
                .clone(),
        })
    }

    pub(super) fn name(&self, host: &Desktop) -> String {
        lock(&host.0.computers)
            .iter()
            .find(|c| c.device == self.device)
            .map_or_else(|| "Kodosi".into(), |c| c.name.clone())
    }
}

pub(crate) struct Listener(Weak<Host>);

impl Desktop {
    pub(crate) fn connect(&self, network: &BackendClient) {
        network.listen_for_windows(Listener(Arc::downgrade(&self.0)));
        let _configured = self.0.network.set(network.clone());
    }

    pub(crate) fn computers(&self, devices: &BTreeMap<String, String>, online: &BTreeSet<String>) {
        let identity = self.0.network.get().and_then(BackendClient::identity);
        *lock(&self.0.computers) = devices
            .iter()
            .filter(|(device, name)| {
                identity
                    .as_ref()
                    .is_some_and(|me| me.enrolled && me.device_id != **device)
                    && online.contains(*device)
                    && super::super::short(device)
                    && super::super::short(name)
            })
            .take(64)
            .map(|(device, name)| DesktopComputer {
                device: device.clone(),
                name: name.clone(),
            })
            .collect();
        let removed = lock(&self.0.run).as_ref().and_then(|run| {
            let device = run
                .channel
                .origin
                .as_ref()
                .map(|o| &o.device)
                .or_else(|| run.route.as_ref().map(|route| &route.computer.device))?;
            (!devices.contains_key(device)).then(|| (run.channel.clone(), run.id.clone()))
        });
        if let Some((channel, id)) = removed {
            Session {
                host: self.clone(),
                channel,
            }
            .stop(Some(&id), "refused");
        }
    }
}

impl Listener {
    // Only reached after the encrypted device call has proved the owner's
    // identity. A video attachment must also match its original control link.
    pub(crate) async fn accept(
        &self,
        device: String,
        link: WindowLink,
        ended: CancellationToken,
    ) -> Option<PipeEnds> {
        let host = Desktop(self.0.upgrade()?);
        match link {
            WindowLink::Control { run } => {
                let session = host.channel(Some(Origin::new(run, device, ended)));
                let (to_actor, receiver) = mpsc::channel(8);
                let (sender, from_actor) = mpsc::channel(8);
                tokio::spawn(serve(
                    session,
                    PipeEnds {
                        sender: to_actor,
                        receiver: from_actor,
                    },
                ));
                Some(PipeEnds { sender, receiver })
            }
            WindowLink::View { run, seat, name } => {
                if seat.is_nil() || !super::super::short(&name) {
                    return None;
                }
                let channel = {
                    let held = lock(&host.0.run);
                    let channel = held.as_ref()?.channel.clone();
                    let origin = channel.origin.as_ref()?;
                    if origin.run != run || origin.device != device || origin.ended.is_cancelled() {
                        return None;
                    }
                    channel
                };
                let viewer = Viewer::Remote {
                    connection: seat,
                    device: device.clone(),
                    lifetime: ended,
                };
                Session { host, channel }
                    .native_watch(viewer, device, name)
                    .await
                    .ok()
            }
        }
    }
}

async fn respond(session: &Session, origin: &Origin, id: Uuid, request: Request) -> Option<Update> {
    let value = match request {
        Request::Owner { seat, intent } => {
            if !intent.valid()
                || matches!(
                    intent,
                    Intent::LiveReady { .. }
                        | Intent::LiveChoose { .. }
                        | Intent::LiveWindow { .. }
                )
            {
                return None;
            }
            session.native_owner(origin.viewer(seat)?, intent).await
        }
        Request::Agent { request, tool } => {
            if !super::super::short(&request) {
                return None;
            }
            let result = if session.watchable() {
                session.use_tool(Caller::Peer, &request, tool).await
            } else {
                Err("sharing_off")
            }
            .unwrap_or_else(|code| Reply::Failed {
                code: code.into(),
                message: None,
            });
            CanvasAnswer::DesktopTool { result }
        }
        Request::Leave { .. } => return None,
    };
    Some(Update::Answer {
        id,
        value: Box::new(value),
    })
}

async fn serve(session: Session, mut link: PipeEnds) {
    let _close = DropGuard::new((), |()| session.close());
    let Some(origin) = session.channel.origin.as_ref() else {
        return;
    };
    let mut changes = session.subscribe();
    let mut calls = FuturesUnordered::new();
    let mut started = false;
    let mut finished = false;
    let expiry = Instant::now() + CALL * 2;
    let send = async |update: Update| {
        let Ok(message) = serde_json::to_vec(&update) else {
            return false;
        };
        tokio::select! {
            biased;
            () = origin.ended.cancelled() => false,
            result = timeout(CALL, link.sender.send(message)) => matches!(result, Ok(Ok(()))),
        }
    };
    loop {
        if finished && calls.is_empty() {
            let reason = lock(&session.channel.ended)
                .unwrap_or("target_gone")
                .to_owned();
            if send(Update::Ended { reason }).await {
                tokio::select! {
                    () = origin.ended.cancelled() => (),
                    () = link.sender.closed() => (),
                    () = tokio::time::sleep(CALL) => (),
                }
            }
            break;
        }
        let update = tokio::select! {
            biased;
            () = origin.ended.cancelled() => break,
            changed = changes.changed(), if !finished => {
                if changed.is_err() { break; }
                let held = lock(&session.host.0.run);
                changes.borrow_and_update();
                let Some(run) = held.as_ref().filter(|r| session.same(r)) else {
                    finished = true;
                    continue;
                };
                started = true;
                let seat = match &run.owner {
                    Some(Viewer::Remote { connection, .. }) => Some(*connection),
                    _ => None,
                };
                let viewer = Viewer::Remote {
                    connection: seat.unwrap_or_default(),
                    device: origin.device.clone(),
                    lifetime: origin.ended.clone(),
                };
                let state = Box::new(session.visible(Some(run), &viewer));
                Update::Changed { state, seat }
            }
            () = tokio::time::sleep_until(expiry), if !started && !finished => break,
            Some(answer) = calls.next() => {
                let Some(answer) = answer else { break };
                answer
            }
            incoming = link.receiver.recv(), if !finished && calls.len() < MAX_PENDING => {
                let Some(bytes) = incoming else { break };
                if bytes.len() > ::desktop::MAX_REQUEST { break; }
                let Ok((id, request)) = serde_json::from_slice(&bytes) else { break };
                if let Request::Leave { seat } = request {
                    if let Some(lifetime) = lock(&origin.viewers).remove(&seat) {
                        lifetime.cancel();
                    }
                    continue;
                }
                calls.push(respond(&session, origin, id, request));
                continue;
            }
        };
        if !send(update).await {
            break;
        }
    }
}

struct Call {
    request: Request,
    reply: oneshot::Sender<CanvasAnswer>,
    viewer: Option<(Uuid, CancellationToken)>,
}

#[derive(Clone)]
pub(super) struct Route {
    pub(super) computer: DesktopComputer,
    run: Uuid,
    local: Uuid,
    holder: Option<Uuid>,
    send: mpsc::Sender<Call>,
    end: CancellationToken,
}

impl Route {
    pub(super) async fn open(
        session: &Session,
        computer: DesktopComputer,
        run: Uuid,
    ) -> Result<Self, &'static str> {
        let network = session.host.0.network.get().ok_or("unsupported")?;
        let end = CancellationToken::new();
        let link = timeout(
            CALL,
            network.window_link(&computer.device, WindowLink::Control { run }, end.clone()),
        )
        .await
        .map_err(|_| "offline")?
        .map_err(|_| "offline")?;
        Ok(Self::connected(session, computer, run, end, link))
    }

    fn connected(
        session: &Session,
        computer: DesktopComputer,
        run: Uuid,
        end: CancellationToken,
        link: PipeEnds,
    ) -> Self {
        let (send, calls) = mpsc::channel(MAX_PENDING);
        let local = Uuid::now_v7();
        tokio::spawn(drive(
            link,
            calls,
            end.clone(),
            Arc::downgrade(&session.channel),
            Arc::downgrade(&session.host.0),
            local,
        ));
        Self {
            computer,
            run,
            local,
            holder: None,
            send,
            end,
        }
    }

    pub(super) fn end(&self) {
        self.end.cancel();
    }

    fn seat(&self, viewer: &Viewer) -> Uuid {
        match viewer {
            Viewer::Local => self.local,
            Viewer::Remote { connection, .. } => *connection,
        }
    }

    pub(super) fn visible(&self, viewer: &Viewer, run: &WindowRun) -> State {
        let mut state = run.state.clone();
        state.revision = *run.channel.revision.borrow();
        if !viewer.live() || self.holder.is_some_and(|id| id != self.seat(viewer)) {
            state.mine = false;
            state.input_generation = None;
            state.can_resume = false;
        }
        state
    }

    async fn call(
        &self,
        request: Request,
        viewer: Option<&Viewer>,
    ) -> Result<CanvasAnswer, &'static str> {
        let (reply, wait) = oneshot::channel();
        let viewer = match viewer {
            Some(Viewer::Remote {
                connection,
                lifetime,
                ..
            }) => Some((*connection, lifetime.clone())),
            _ => None,
        };
        self.send
            .try_send(Call {
                request,
                reply,
                viewer,
            })
            .map_err(|_| "busy")?;
        let abandoned = self.end.clone().drop_guard();
        let value = timeout(Duration::from_secs(56), wait)
            .await
            .map_err(|_| "outcome_unknown")?;
        abandoned.disarm();
        value.map_err(|_| "outcome_unknown")
    }

    pub(super) async fn tool(&self, request: &str, tool: Tool) -> Result<Reply, &'static str> {
        match self
            .call(
                Request::Agent {
                    request: request.to_owned(),
                    tool,
                },
                None,
            )
            .await?
        {
            CanvasAnswer::DesktopTool { result } => Ok(result),
            _ => Err("outcome_unknown"),
        }
    }

    pub(super) async fn owner(
        &self,
        viewer: &Viewer,
        intent: Intent,
    ) -> Result<State, &'static str> {
        let answer = self
            .call(
                Request::Owner {
                    seat: self.seat(viewer),
                    intent,
                },
                Some(viewer),
            )
            .await?;
        match answer {
            CanvasAnswer::Desktop { mut state } if viewer.live() && state.valid() => {
                state.computer = Some(self.computer.clone());
                Ok(state)
            }
            _ => Err("refused"),
        }
    }

    pub(super) async fn watch(
        &self,
        network: &BackendClient,
        viewer: &Viewer,
        name: String,
    ) -> Result<PipeEnds, Text> {
        let unavailable = || Text::plain("This window is not available.");
        if !viewer.live() || self.end.is_cancelled() {
            return Err(unavailable());
        }
        let link = WindowLink::View {
            run: self.run,
            seat: self.seat(viewer),
            name,
        };
        timeout(
            CALL,
            network.window_link(&self.computer.device, link, self.end.child_token()),
        )
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())
    }
}

async fn drive(
    mut pipe: PipeEnds,
    mut calls: mpsc::Receiver<Call>,
    end: CancellationToken,
    channel: Weak<Channel>,
    host: Weak<Host>,
    local: Uuid,
) {
    let _closed = end.clone().drop_guard();
    let mut reason = "target_gone";
    let mut check = tokio::time::interval(Duration::from_secs(1));
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut pending = HashMap::<Uuid, oneshot::Sender<CanvasAnswer>>::new();
    let mut viewers = HashSet::new();
    let mut leaves = FuturesUnordered::new();
    // Keep draining replies while the other direction is full. Otherwise two
    // full pipes could wait on each other and lose the final stop receipt.
    let mut room = None;
    loop {
        let (id, request) = tokio::select! {
            biased;
            () = end.cancelled() => break,
            _ = check.tick() => {
                let Some(host) = host.upgrade() else { break };
                let caller = lock(&host.run).as_ref()
                    .filter(|run| run.route.as_ref().is_some_and(|r| r.local == local))
                    .map(|run| run.program);
                if caller.is_some_and(|program| !program.live()) { break; }
                continue;
            }
            slot = pipe.sender.reserve(), if room.is_none() => {
                let Ok(slot) = slot else { break };
                room = Some(slot);
                continue;
            }
            Some(seat) = leaves.next(), if room.is_some() => {
                viewers.remove(&seat);
                (Uuid::nil(), Request::Leave { seat })
            }
            value = pipe.receiver.recv() => {
                let Some(value) = value else { break };
                let Ok(update) = serde_json::from_slice::<Update>(&value) else { break };
                match update {
                    Update::Answer { id, value } => {
                        let Some(reply) = pending.remove(&id) else { break };
                        drop(reply.send(*value));
                    }
                    Update::Changed { mut state, seat } => {
                        let (Some(channel), Some(host)) = (channel.upgrade(), host.upgrade()) else { break };
                        let mut held = lock(&host.run);
                        let Some(run) = held.as_mut().filter(|r| Arc::ptr_eq(&r.channel, &channel)) else { continue };
                        let Some(route) = run.route.as_mut().filter(|r| r.local == local) else { continue };
                        if state.run.as_deref() != Some(&run.id) || !state.valid()
                            || state.mine && seat.is_none()
                            || !state.controls.is_empty() || state.choice.is_some() || state.target.is_some() { break; }
                        if state.revision <= run.state.revision { continue; }
                        if state.phase != Phase::Live || state.generation != run.state.generation {
                            channel.live.clear();
                        }
                        state.computer = Some(route.computer.clone());
                        route.holder = seat;
                        run.state = *state;
                        channel.changed();
                    }
                    Update::Ended { reason: remote } => {
                        reason = match remote.as_str() {
                            "released" => "released",
                            "stopped" => "stopped",
                            "refused" => "refused",
                            "outcome_unknown" => "outcome_unknown",
                            _ => "target_gone",
                        };
                        break;
                    }
                }
                continue;
            }
            call = calls.recv(), if room.is_some() && pending.len() < MAX_PENDING => {
                let Some(call) = call else { break };
                if let Some((seat, lifetime)) = call.viewer {
                    if lifetime.is_cancelled() { continue; }
                    if viewers.insert(seat) {
                        if viewers.len() > crate::protocol::TERMINAL_VIEWERS_MOST { break; }
                        leaves.push(async move { lifetime.cancelled().await; seat });
                    }
                }
                let id = Uuid::now_v7();
                pending.insert(id, call.reply);
                (id, call.request)
            }
        };
        let (Some(slot), Ok(message)) = (room.take(), serde_json::to_vec(&(id, request))) else {
            break;
        };
        slot.send(message);
    }
    if let (Some(channel), Some(host)) = (channel.upgrade(), host.upgrade()) {
        let session = Session {
            host: Desktop(host),
            channel,
        };
        if let Some(route) = session.route().filter(|r| r.local == local) {
            session.stop(Some(&route.run.to_string()), reason);
        }
    }
}

impl Session {
    pub(super) fn route(&self) -> Option<Route> {
        let held = lock(&self.host.0.run);
        let run = held.as_ref().filter(|r| self.same(r))?;
        run.route.clone()
    }

    pub(crate) async fn owner(&self, viewer: Viewer, intent: Intent) -> CanvasAnswer {
        let live_read = matches!(intent, Intent::LiveRead { .. });
        if let Intent::LiveRead {
            run, generation, ..
        }
        | Intent::LiveAct {
            run, generation, ..
        } = &intent
        {
            self.channel.live.replace_turn(&viewer, run, *generation);
        }
        let result = if self.closed() || self.shared() || !viewer.live() || !intent.valid() {
            Err("refused")
        } else {
            match intent {
                Intent::State {} => Ok(CanvasAnswer::Desktop {
                    state: self.state(&viewer),
                }),
                Intent::LiveReady {} | Intent::LiveChoose { .. } => {
                    self.live_model(&viewer, intent).await
                }
                Intent::LiveWindow { pid, window } => {
                    if matches!(viewer, Viewer::Local) && cfg!(target_os = "macos") {
                        self.open_live(pid, window)
                            .await
                            .map(|()| CanvasAnswer::Desktop {
                                state: self.state(&viewer),
                            })
                    } else {
                        Err("refused")
                    }
                }
                _ => match self.route() {
                    None => Ok(self.native_owner(viewer.clone(), intent).await),
                    Some(route) => route.owner(&viewer, intent).await.and_then(|mut state| {
                        if state.run.is_some() {
                            let active = self.state(&viewer);
                            if active.run != state.run || active.generation > state.generation {
                                return Err("stale_view");
                            }
                            state.revision = active.revision;
                        }
                        Ok(CanvasAnswer::Desktop { state })
                    }),
                },
            }
        };
        if self.closed() || self.shared() || !viewer.live() {
            return CanvasAnswer::Desktop {
                state: State::default(),
            };
        }
        let answer = result.unwrap_or_else(|code| {
            let mut state = self.state(&viewer);
            state.result = Some(code.into());
            CanvasAnswer::Desktop { state }
        });
        if live_read && let CanvasAnswer::Desktop { state } = &answer {
            self.channel.live.offer(&viewer, state);
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn forwarded_control_is_private_to_its_viewer_and_does_not_lose_stop_receipts() {
        let root = tempfile::tempdir().unwrap();
        let host = || {
            Desktop::new(
                root.path(),
                ScreenHost::new(root.path(), watch::channel(None).1),
            )
        };
        let source = host().session();
        let id = Uuid::now_v7();
        let target = host().channel(Some(Origin::new(
            id,
            "studio".into(),
            CancellationToken::new(),
        )));
        let (sender, to_target) = mpsc::channel(1);
        let (to_source, receiver) = mpsc::channel(1);
        tokio::spawn(serve(
            target.clone(),
            PipeEnds {
                sender: to_source,
                receiver: to_target,
            },
        ));
        let route = Route::connected(
            &source,
            DesktopComputer {
                device: "mini".into(),
                name: "Mini".into(),
            },
            id,
            CancellationToken::new(),
            PipeEnds { sender, receiver },
        );
        let connection = Uuid::now_v7();
        let phone = CancellationToken::new();
        let viewer = Viewer::Remote {
            connection,
            device: "phone".into(),
            lifetime: phone.clone(),
        };
        let reads = (0..MAX_PENDING).map(|_| route.owner(&viewer, Intent::State {}));
        for reply in futures_util::future::join_all(reads).await {
            reply.unwrap();
        }
        let caller = Caller::Local(Identity::of(std::process::id()).unwrap());
        let mut run = WindowRun::new(&source.channel, caller, id);
        run.route = Some(route);
        let stopped = run.stopped.clone();
        *lock(&source.host.0.run) = Some(run);
        let mut changes = source.subscribe();
        let mut grant = WindowRun::new(&target.channel, Caller::Peer, id);
        let holder = target
            .channel
            .origin
            .as_ref()
            .unwrap()
            .viewer(connection)
            .unwrap();
        let Viewer::Remote { lifetime, .. } = holder.clone() else {
            unreachable!()
        };
        grant.owner = Some(holder);
        grant.state.phase = Phase::Live;
        grant.state.generation = 2;
        *lock(&target.host.0.run) = Some(grant);
        target.channel.changed();
        timeout(CALL, changes.changed()).await.unwrap().unwrap();
        assert!(source.state(&viewer).mine);
        let spectator = source.state(&Viewer::Local);
        assert!(!spectator.mine && !spectator.can_resume && spectator.input_generation.is_none());
        assert_eq!(spectator.computer.unwrap().device, "mini");
        tokio::time::advance(CALL * 3).await;
        phone.cancel();
        timeout(CALL, lifetime.cancelled()).await.unwrap();
        assert!(!target.channel.origin.as_ref().unwrap().ended.is_cancelled());
        let route = source.route().unwrap();
        assert!(route.owner(&viewer, Intent::State {}).await.is_err());
        assert!(!route.end.is_cancelled());

        let CanvasAnswer::Desktop { state } = source
            .owner(
                Viewer::Local,
                Intent::Stop {
                    run: id.to_string(),
                },
            )
            .await
        else {
            panic!("missing stop receipt")
        };
        assert_eq!(state.phase, Phase::Idle);
        assert_eq!(state.result.as_deref(), Some("stopped"));
        timeout(CALL, stopped.cancelled()).await.unwrap();
        assert!(!source.host.busy() && !target.host.busy());
        assert_eq!(
            source
                .use_tool(caller, "wait", Tool::WaitResume {})
                .await
                .unwrap_err(),
            "stopped"
        );
    }

    #[tokio::test]
    async fn a_broken_link_retires_a_handoff_before_the_first_observation() {
        let root = tempfile::tempdir().unwrap();
        let host = Desktop::new(
            root.path(),
            ScreenHost::new(root.path(), watch::channel(None).1),
        );
        let source = host.session();
        let id = Uuid::now_v7();
        let (sender, _requests) = mpsc::channel(1);
        let (updates, receiver) = mpsc::channel(1);
        let mut run = WindowRun::new(
            &source.channel,
            Caller::Local(Identity::of(std::process::id()).unwrap()),
            id,
        );
        run.route = Some(Route::connected(
            &source,
            DesktopComputer {
                device: "mini".into(),
                name: "Mini".into(),
            },
            id,
            CancellationToken::new(),
            PipeEnds { sender, receiver },
        ));
        let stopped = run.stopped.clone();
        let mut state = run.state.clone();
        state.revision = Some(3);
        state.generation = 2;
        state.phase = Phase::Paused;
        let mut changed = source.subscribe();
        *lock(&host.0.run) = Some(run);
        updates
            .send(
                serde_json::to_vec(&Update::Changed {
                    state: Box::new(state),
                    seat: None,
                })
                .unwrap(),
            )
            .await
            .unwrap();
        timeout(CALL, changed.changed()).await.unwrap().unwrap();
        assert_eq!(source.state(&Viewer::Local).phase, Phase::Paused);
        drop(updates);
        timeout(CALL, stopped.cancelled()).await.unwrap();
        assert!(!host.busy());
    }

    #[tokio::test]
    async fn physical_input_at_the_destination_ends_the_route_without_remote_handback() {
        let root = tempfile::tempdir().unwrap();
        let host = Desktop::new(
            root.path(),
            ScreenHost::new(root.path(), watch::channel(None).1),
        );
        let id = Uuid::now_v7();
        let session = host.channel(Some(Origin::new(
            id,
            "studio".into(),
            CancellationToken::new(),
        )));
        let mut run = WindowRun::new(&session.channel, Caller::Peer, id);
        run.state.phase = Phase::Agent;
        let stopped = run.stopped.clone();
        *lock(&host.0.run) = Some(run);
        session.interrupt(&id.to_string(), 1, true, false).await;
        timeout(CALL, stopped.cancelled()).await.unwrap();
        assert!(!host.busy());
        assert_eq!(
            session.state(&Viewer::Local).result.as_deref(),
            Some("stopped")
        );
    }

    #[tokio::test]
    async fn an_offline_space_never_redirects_input_to_the_local_computer() {
        let root = tempfile::tempdir().unwrap();
        let host = Desktop::new(
            root.path(),
            ScreenHost::new(root.path(), watch::channel(None).1),
        );
        let session = host.session();
        let caller = Caller::Local(Identity::of(std::process::id()).unwrap());
        lock(&host.0.computers).push(DesktopComputer {
            device: "mini".into(),
            name: "Mini".into(),
        });
        let Reply::Spaces {
            computer,
            computers,
        } = session
            .use_tool(caller, "devices", Tool::Spaces {})
            .await
            .unwrap()
        else {
            panic!("missing agent destinations")
        };
        assert!(computer.is_none());
        assert_eq!(computers[0].device, "mini");
        lock(&host.0.computers).clear();
        let select = Tool::Focus {
            window: "Editor".into(),
            computer: Some(computers[0].device.clone()),
            find: None,
        };
        assert_eq!(
            session
                .use_tool(caller, "a", select.clone())
                .await
                .unwrap_err(),
            "offline"
        );
        assert_eq!(
            session
                .use_tool(Caller::Peer, "b", select.clone())
                .await
                .unwrap_err(),
            "refused"
        );
        session.set_shared(true);
        assert_eq!(
            session.use_tool(caller, "c", select).await.unwrap_err(),
            "refused"
        );
        assert!(!host.busy());
    }
}
