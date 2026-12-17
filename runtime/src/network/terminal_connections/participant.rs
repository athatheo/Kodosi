use std::collections::VecDeque;

use tokio::sync::watch;
use tokio_util::{sync::DropGuard, task::AbortOnDropHandle};

use super::{
    channel::{Channel, Transport},
    media,
    peers::Media,
    route::{Finder, Path, Paths, Role, Route},
    wire::{ControlResult, FILE_PART, FileArrival, FileOffer, FileStep, FileUse, Frame},
    *,
};
use crate::network::untrusted;
use crate::text::Text;

const ACKNOWLEDGE_BYTES: u64 = 4 * 1024;
const ACKNOWLEDGE_DELAY: Duration = Duration::from_millis(20);
const UNCONFIRMED_INPUT: u64 = 64 * 1024;
const PROGRESS_SPACING: Duration = Duration::from_millis(100);
const FILE_TRANSIT_SECONDS: f64 = 0.5;

fn file_not_confirmed() -> Text {
    text!("The other computer did not confirm the file. Send it again.")
}

struct Upload {
    id: Uuid,
    file: crate::terminal::SentFile,
    reply: oneshot::Sender<Result<Option<String>>>,
    asked: bool,
    sent: u64,
    received: u64,
    parts: VecDeque<(u64, tokio::time::Instant)>,
    arrivals: VecDeque<(u64, u64)>,
    round_trip: Duration,
    speed: f64,
    told: tokio::time::Instant,
    deadline: tokio::time::Instant,
}

impl Upload {
    fn new(
        id: Uuid,
        file: crate::terminal::SentFile,
        reply: oneshot::Sender<Result<Option<String>>>,
        now: tokio::time::Instant,
    ) -> Self {
        Self {
            id,
            file,
            reply,
            asked: false,
            sent: 0,
            received: 0,
            parts: VecDeque::new(),
            arrivals: VecDeque::new(),
            round_trip: Duration::MAX,
            speed: 0.0,
            told: now,
            deadline: now + CONTROL_TIMEOUT,
        }
    }

    fn wants_part(&self) -> bool {
        let transit = (2.0 * self.round_trip.as_secs_f64()).min(FILE_TRANSIT_SECONDS);
        self.asked
            && self.sent < self.file.bytes.len() as u64
            && (self.sent == self.received
                || ((self.sent - self.received) as f64) < self.speed * transit)
    }

    fn part(&mut self, now: tokio::time::Instant) -> Result<Frame> {
        let start = usize::try_from(self.sent).map_err(|_| Error::Text(file_not_confirmed()))?;
        let end = self.file.bytes.len().min(start + FILE_PART);
        let frame = Frame::FilePart {
            id: self.id,
            offset: self.sent,
            bytes: self.file.bytes.slice(start..end),
        };
        self.sent = end as u64;
        self.parts.push_back((self.sent, now));
        Ok(frame)
    }

    fn received(&mut self, received: u64, at: u64, now: tokio::time::Instant) -> Result<()> {
        if received < self.received || received > self.sent {
            return Err(invalid(
                "The host confirmed bytes of the file that were not sent.",
            ));
        }
        self.received = received;
        while let Some(&(end, left)) = self.parts.front()
            && end <= received
        {
            self.parts.pop_front();
            let trip = now.saturating_duration_since(left);
            if !trip.is_zero() {
                self.round_trip = self.round_trip.min(trip);
            }
        }
        let span = u64::try_from(self.round_trip.as_micros()).unwrap_or(u64::MAX);
        while self
            .arrivals
            .get(1)
            .is_some_and(|&(then, _)| then.saturating_add(span) <= at)
        {
            self.arrivals.pop_front();
        }
        if let Some(&(then, before)) = self.arrivals.front()
            && then.saturating_add(span) <= at
            && then < at
        {
            self.speed = self
                .speed
                .max((received - before) as f64 * 1e6 / (at - then) as f64);
        }
        self.arrivals.push_back((at, received));
        Ok(())
    }
}

type ControlReply = oneshot::Sender<Result<Value>>;

struct Pending {
    reply: ControlReply,
    deadline: tokio::time::Instant,
    closes: bool,
    read: Option<Vec<u8>>,
}

pub(super) async fn connect(
    network: BackendClient,
    credentials: Credentials,
    id: Uuid,
) -> Result<RemoteConnection> {
    if !credentials.enrolled {
        return Err(Error::EnrollmentRequired);
    }
    let opened = async {
        let (mut dto, kept) = network.known_session(&credentials, id).await?;
        let (channel, public, paths, pipe) = match open(&network, &credentials, &dto).await {
            Err(
                Error::Stale
                | Error::Backend {
                    status: 404 | 409, ..
                },
            ) if kept => {
                dto = network.fetch_session(&credentials, id).await?;
                open(&network, &credentials, &dto).await?
            }
            opened => opened?,
        };
        Ok((dto, channel, public, paths, pipe))
    };
    let (dto, channel, public, paths, pipe) = tokio::select! {
        biased;
        () = credentials.cancel.cancelled() => Err(Error::Stale),
        opened = opened => opened,
    }?;
    let (updates_tx, updates) = mpsc::channel(128);
    let (commands, commands_rx) = mpsc::channel(128);
    network.check_credentials(&credentials)?;
    let cancellation = credentials.cancel.child_token();
    {
        let mut connections = network.inner.connections.lock().await;
        connections.retain(|token| !token.is_cancelled());
        connections.push(cancellation.clone());
    }
    let session = dto.clone().into();
    let cancel = cancellation.clone();
    let peers = network.peers(&credentials).ok();
    let own = dto.owner_user_id == credentials.user_id;
    let (late, path, link) = (paths.late(), paths.path(), paths.link());
    let finder = Finder::viewer(
        peers,
        paths,
        (public.clone(), pipe, own),
        Arc::clone(&network.inner.link),
    );
    tokio::spawn(async move {
        let mut viewer = Viewer::new(
            channel,
            commands_rx,
            updates_tx.clone(),
            finder,
            (late, path, link),
            !dto.dosi,
        );
        let result = tokio::select! {
            () = cancel.cancelled() => Ok(()),
            () = network.inner.shutdown.cancelled() => Ok(()),
            result = viewer.run(&network, &credentials, &dto, &public) => result,
        };
        if let Err(error) = &result {
            viewer.settle(error);
        }
        if !cancel.is_cancelled() {
            let reason = result.err().map_or_else(
                || text!("The connection to the session ended."),
                |error| error.text(),
            );
            let _outcome = updates_tx.try_send(RemoteUpdate::Closed {
                reason: viewer.unconfirmed(reason),
            });
        }
        cancel.cancel();
        viewer.channel.close().await;
    });
    Ok(RemoteConnection {
        session,
        updates,
        commands,
        cancellation,
    })
}

async fn open(
    network: &BackendClient,
    credentials: &Credentials,
    dto: &SessionDto,
) -> Result<(Channel<Route>, Vec<u8>, Paths, Uuid)> {
    let pipe = network.inner.link.open(dto.id, dto.incarnation_id).await?;
    let id = pipe.id();
    let (route, paths) = Route::new(pipe, Role::Viewer);
    let host_key = |owner: &crate::identity::pins::VerifiedIdentity| {
        owner
            .devices
            .get(&dto.host_device_id)
            .map(|certificate| certificate.sig_public_key.clone())
    };
    let known = if let Some(project) = dto
        .project_id
        .filter(|_| dto.owner_user_id != credentials.user_id)
    {
        network
            .project_identity(credentials, project, &dto.owner_user_id)
            .await?
    } else {
        network
            .known_identity(credentials, &dto.owner_user_id)
            .await?
    };
    let public = match host_key(&known) {
        Some(public) => public,
        None => host_key(
            &network
                .fetch_identity_with(credentials, &dto.owner_user_id)
                .await?,
        )
        .ok_or_else(|| Error::Trust(text!("The hosting device is not approved.")))?,
    };
    let mut channel = Channel::connect(
        route,
        &*network.channel_keys(credentials)?,
        &dto.host_device_id,
        &public,
    )
    .await?;
    let version = channel.version()?;
    match tokio::time::timeout(Duration::from_secs(20), channel.receive())
        .await
        .map_err(|_| Error::Closed)??
    {
        Some((Frame::Accept(accept), _)) => {
            if accept.protocol_version != version {
                return Err(Error::ChannelVersion {
                    peer_newer: accept.protocol_version > version,
                });
            }
            if (
                accept.session_id,
                accept.incarnation_id,
                accept.host_device_id.as_str(),
                accept.canvas_only,
            ) != (
                dto.id,
                dto.incarnation_id,
                dto.host_device_id.as_str(),
                dto.dosi,
            ) {
                return Err(untrusted("The host answered for another session."));
            }
            Ok((channel, public, paths, id))
        }
        Some((Frame::Refuse(refuse), _)) => Err(match refuse.code.as_str() {
            "busy" => Error::Busy,
            "access" => Error::Backend {
                status: 403,
                message: refuse.message,
                limit: None,
            },
            _ => Error::Text(refuse.message),
        }),
        _ => Err(Error::Closed),
    }
}

async fn host_trusted(
    network: &BackendClient,
    credentials: &Credentials,
    dto: &SessionDto,
    public: &[u8],
) -> Result<()> {
    let current_credentials = network.credentials()?;
    network.check_credentials(credentials)?;
    let current: SessionDto = network
        .inner
        .http
        .device(
            Method::GET,
            &format!("api/sessions/{}", dto.id),
            &current_credentials,
            None,
        )
        .await?;
    if current.incarnation_id != dto.incarnation_id {
        return Err(Error::Stale);
    }
    let owner = if let Some(project) = dto
        .project_id
        .filter(|_| dto.owner_user_id != credentials.user_id)
    {
        network
            .project_identity(&current_credentials, project, &dto.owner_user_id)
            .await?
    } else {
        network
            .fetch_identity_with(&current_credentials, &dto.owner_user_id)
            .await?
    };
    if owner
        .devices
        .get(&dto.host_device_id)
        .is_none_or(|certificate| certificate.sig_public_key != public)
    {
        return Err(Error::Trust(text!(
            "The hosting device is no longer trusted."
        )));
    }
    Ok(())
}

struct ViewerPipe {
    incoming: pipe::Incoming,
    _forwarder: DropGuard,
    video: Video,
}

enum Video {
    Idle,
    Offered(u16),
    Playing {
        media: Media,
        _receiver: AbortOnDropHandle<()>,
    },
}

impl ViewerPipe {
    fn relink(&mut self, link: Option<&Media>) {
        match (&self.video, link) {
            (Video::Offered(flow), Some(media)) => {
                self.video = match media::receive(media, *flow, self.incoming.frames.clone()) {
                    Some(receiver) => Video::Playing {
                        media: media.clone(),
                        _receiver: receiver,
                    },
                    None => Video::Idle,
                };
            }
            (Video::Playing { media, .. }, Some(current)) if media.same(current) => {}
            (Video::Playing { .. }, _) | (Video::Offered(_), None) => self.video = Video::Idle,
            _ => {}
        }
    }
}

struct Viewer<T> {
    channel: Channel<T>,
    commands: mpsc::Receiver<RemoteRequest>,
    updates: mpsc::Sender<RemoteUpdate>,
    pending: BTreeMap<Uuid, Pending>,
    snapshot: Vec<u8>,
    snapshot_sequence: Option<u64>,
    started: bool,
    ended: bool,
    received: u64,
    acknowledged: u64,
    acknowledge_at: Option<tokio::time::Instant>,
    heartbeat: u32,
    heard: tokio::time::Instant,
    input_sent: u64,
    input_confirmed: u64,
    deliveries: VecDeque<(u64, oneshot::Sender<()>)>,
    late: Option<watch::Receiver<bool>>,
    stalled: bool,
    path: Option<watch::Receiver<Path>>,
    told_path: Path,
    link: Option<watch::Receiver<Option<Media>>>,
    pipes: BTreeMap<Uuid, ViewerPipe>,
    finder: Finder,
    upload: Option<Upload>,
}

impl<T: Transport> Viewer<T> {
    fn new(
        channel: Channel<T>,
        commands: mpsc::Receiver<RemoteRequest>,
        updates: mpsc::Sender<RemoteUpdate>,
        finder: Finder,
        (late, path, link): (
            watch::Receiver<bool>,
            watch::Receiver<Path>,
            watch::Receiver<Option<Media>>,
        ),
        terminal: bool,
    ) -> Self {
        Self {
            channel,
            commands,
            updates,
            pending: BTreeMap::new(),
            snapshot: Vec::new(),
            snapshot_sequence: None,
            started: !terminal,
            ended: false,
            received: 0,
            acknowledged: 0,
            acknowledge_at: None,
            heartbeat: 0,
            heard: tokio::time::Instant::now(),
            input_sent: 0,
            input_confirmed: 0,
            deliveries: VecDeque::new(),
            late: Some(late),
            stalled: false,
            path: Some(path),
            told_path: Path::Relay,
            link: Some(link),
            pipes: BTreeMap::new(),
            finder,
            upload: None,
        }
    }

    fn unconfirmed(&self, reason: Text) -> Text {
        match self.input_sent - self.input_confirmed {
            0 => reason,
            _ => text!(
                "{reason} Kodosi did not send some of your last input.",
                reason = reason
            ),
        }
    }

    fn settle(&mut self, error: &Error) {
        if !self.ended && !matches!(error, Error::Backend { status: 404, .. }) {
            return;
        }
        for (_, pending) in std::mem::take(&mut self.pending) {
            if pending.closes {
                drop(pending.reply.send(Ok(Value::Null)));
            }
        }
    }

    async fn run(
        &mut self,
        network: &BackendClient,
        credentials: &Credentials,
        dto: &SessionDto,
        public: &[u8],
    ) -> Result<()> {
        let generation = credentials.generation;
        let timer = tokio::time::sleep_until(tokio::time::Instant::now());
        tokio::pin!(timer);
        let mut trust = tokio::time::interval(TRUST_CHECK);
        trust.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        trust.tick().await;
        loop {
            check_generation(network, generation)?;
            if self.step(timer.as_mut(), &mut trust).await? {
                match host_trusted(network, credentials, dto, public).await {
                    Err(error) if error.unanswered() => {
                        tracing::warn!(%error, "host trust check got no answer; it will be tried again");
                    }
                    result => result?,
                }
            }
            if self.updates.is_closed() {
                return Ok(());
            }
        }
    }

    async fn step(
        &mut self,
        mut timer: std::pin::Pin<&mut tokio::time::Sleep>,
        trust: &mut tokio::time::Interval,
    ) -> Result<bool> {
        let due = self.due();
        if due < timer.deadline() || timer.is_elapsed() {
            timer.as_mut().reset(due);
        }
        let acknowledge = self.acknowledge_at;
        tokio::select! {
            _ = trust.tick() => return Ok(true),
            () = timer => self.expire()?,
            () = self.updates.closed() => {}
            alive = changed(&mut self.late) => {
                if !alive {
                    self.late = None;
                }
            }
            alive = changed(&mut self.path) => {
                if !alive {
                    self.path = None;
                }
            }
            alive = changed(&mut self.link) => {
                if !alive {
                    self.link = None;
                }
                let media = self.link.as_mut().and_then(|link| link.borrow_and_update().clone());
                for pipe in self.pipes.values_mut() {
                    pipe.relink(media.as_ref());
                }
            }
            () = std::future::ready(()), if self.upload.as_ref().is_some_and(Upload::wants_part) => self.send_part().await?,
            () = async { tokio::time::sleep_until(acknowledge.unwrap_or_else(tokio::time::Instant::now)).await }, if acknowledge.is_some() => {
                self.acknowledge().await?;
            }
            request = self.commands.recv(), if self.input_sent - self.input_confirmed < UNCONFIRMED_INPUT => match request {
                Some(request) => self.request(request).await?,
                None => return Err(Error::Closed),
            },
            frame = self.channel.receive() => match frame? {
                Some((frame, size)) => self.frame(frame, size as u64).await?,
                None => return Err(Error::Closed),
            },
            Some(frame) = self.finder.next() => {
                self.channel.send(&frame).await?;
            }
        }
        self.tell_stalled().await?;
        self.tell_path().await?;
        Ok(false)
    }

    fn due(&self) -> tokio::time::Instant {
        let pending = self.pending.values().map(|pending| pending.deadline);
        let upload = self.upload.as_ref().map(|upload| upload.deadline);
        pending
            .chain(upload)
            .fold(self.heard + CHANNEL_SILENCE, std::cmp::min)
    }

    fn expire(&mut self) -> Result<()> {
        let now = tokio::time::Instant::now();
        if self.heard.elapsed() >= CHANNEL_SILENCE {
            return Err(Error::Text(text!("The session's computer did not answer.")));
        }
        let expired = self
            .pending
            .iter()
            .filter(|(_, pending)| pending.deadline <= now)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in expired {
            if let Some(pending) = self.pending.remove(&id) {
                drop(pending.reply.send(Err(Error::Text(text!(
                    "The session's computer did not confirm the operation, and Kodosi did not send it again."
                )))));
            }
        }
        if let Some(upload) = self.upload.take_if(|upload| upload.deadline <= now) {
            drop(upload.reply.send(Err(Error::Text(file_not_confirmed()))));
        }
        Ok(())
    }

    async fn acknowledge(&mut self) -> Result<()> {
        self.acknowledge_at = None;
        if self.received != self.acknowledged {
            self.acknowledged = self.received;
            self.channel
                .send(&Frame::Ack {
                    received: self.received,
                })
                .await?;
        }
        Ok(())
    }

    async fn send_request(
        &mut self,
        frame: Frame,
        reply: ControlReply,
    ) -> Result<Option<ControlReply>> {
        let encoded = match frame.encode() {
            Ok(encoded) => encoded,
            Err(error) => {
                drop(reply.send(Err(error)));
                return Ok(None);
            }
        };
        drop(frame);
        if let Err(error) = self.channel.send_encoded(encoded).await {
            drop(reply.send(Err(invalid(error.to_string()))));
            return Err(error);
        }
        Ok(Some(reply))
    }

    async fn request(&mut self, request: RemoteRequest) -> Result<()> {
        match request {
            RemoteRequest::Checkpoint => {
                if self.started {
                    self.channel.send(&Frame::Refresh).await?;
                }
            }
            RemoteRequest::Control {
                control: TerminalControl::Input { bytes },
                reply,
            } => {
                if !self.started {
                    drop(reply.send(Err(Error::Text(text!(
                        "Wait for the terminal snapshot before sending input."
                    )))));
                    return Ok(());
                }
                if bytes.is_empty() {
                    drop(reply.send(Ok(Value::Null)));
                    return Ok(());
                }
                let length = bytes.len() as u64;
                let frame = Frame::Input {
                    offset: self.input_sent,
                    heartbeat: self.heartbeat,
                    bytes: bytes.into(),
                };
                if let Some(reply) = self.send_request(frame, reply).await? {
                    self.input_sent += length;
                    drop(reply.send(Ok(Value::Null)));
                }
            }
            RemoteRequest::File {
                file,
                to,
                following,
                reply,
            } => self.offer(file, to, following, reply).await?,
            RemoteRequest::Delivered { reply } => {
                self.deliveries.push_back((self.input_sent, reply));
                self.confirm_deliveries();
            }
            RemoteRequest::Control { control, reply } => {
                if !self.started {
                    drop(reply.send(Err(Error::Text(text!(
                        "Wait for the session to open before you change it."
                    )))));
                    return Ok(());
                }
                if self.pending.len() >= 128 {
                    drop(reply.send(Err(Error::Busy)));
                    return Ok(());
                }
                let request_id = Uuid::now_v7();
                let closes = matches!(control, TerminalControl::Close);
                let read = matches!(
                    control,
                    TerminalControl::Canvas {
                        request: crate::canvas::CanvasRequest::Read { .. }
                    }
                );
                let frame = Frame::Control {
                    request_id,
                    control,
                };
                let Some(reply) = self.send_request(frame, reply).await? else {
                    return Ok(());
                };
                self.pending.insert(
                    request_id,
                    Pending {
                        reply,
                        deadline: tokio::time::Instant::now() + CONTROL_TIMEOUT,
                        closes,
                        read: read.then(Vec::new),
                    },
                );
            }
            pipe => self.pipe_request(pipe).await?,
        }
        Ok(())
    }

    async fn pipe_request(&mut self, request: RemoteRequest) -> Result<()> {
        match request {
            RemoteRequest::PipeOpen {
                pipe,
                key,
                name,
                frames,
                lifetime,
            } => {
                self.pipes.insert(
                    pipe,
                    ViewerPipe {
                        incoming: pipe::Incoming::new(frames),
                        _forwarder: lifetime.drop_guard(),
                        video: Video::Idle,
                    },
                );
                self.channel
                    .send(&Frame::PipeOpen { pipe, key, name })
                    .await?;
            }
            RemoteRequest::PipeData { pipe, more, part } => {
                if self.pipes.contains_key(&pipe) {
                    self.channel
                        .send(&Frame::PipeData { pipe, more, part })
                        .await?;
                }
            }
            RemoteRequest::PipeClose { pipe } => {
                if self.pipes.remove(&pipe).is_some() {
                    self.channel.send(&Frame::PipeClose { pipe }).await?;
                }
            }
            RemoteRequest::Control { .. }
            | RemoteRequest::File { .. }
            | RemoteRequest::Delivered { .. }
            | RemoteRequest::Checkpoint => {}
        }
        Ok(())
    }

    async fn pipe_part(&mut self, pipe: Uuid, more: bool, part: Bytes) -> Result<()> {
        let Some(open) = self.pipes.get_mut(&pipe) else {
            return Ok(());
        };
        if !open.incoming.accept(part, more)? {
            self.pipes.remove(&pipe);
            self.channel.send(&Frame::PipeClose { pipe }).await?;
        }
        Ok(())
    }

    async fn frame(&mut self, frame: Frame, size: u64) -> Result<()> {
        self.heard = tokio::time::Instant::now();
        if frame.carries_output() {
            self.received += size;
            if self.received - self.acknowledged >= ACKNOWLEDGE_BYTES {
                self.acknowledge().await?;
            } else if self.acknowledge_at.is_none() {
                self.acknowledge_at = Some(tokio::time::Instant::now() + ACKNOWLEDGE_DELAY);
            }
        }
        match frame {
            Frame::Keyframe {
                next_sequence,
                more,
                part,
            } => {
                if self.snapshot_sequence != Some(next_sequence) {
                    self.snapshot.clear();
                    self.snapshot_sequence = Some(next_sequence);
                }
                if self.snapshot.len() + part.len() > wire::PACKED_SNAPSHOT_LIMIT {
                    return Err(invalid("The terminal snapshot exceeds its bound."));
                }
                self.snapshot.extend_from_slice(&part);
                if more {
                    return Ok(());
                }
                let checkpoint = wire::snapshot(&std::mem::take(&mut self.snapshot))?;
                self.snapshot_sequence = None;
                self.acknowledge().await?;
                if std::mem::replace(&mut self.started, true) {
                    self.update(RemoteUpdate::Resync).await?;
                }
                self.update(RemoteUpdate::Checkpoint {
                    checkpoint,
                    next_sequence,
                })
                .await?;
            }
            Frame::Output {
                first_sequence,
                chunks,
            } => {
                for (sequence, bytes) in (first_sequence..).zip(chunks) {
                    self.update(RemoteUpdate::Raw { sequence, bytes }).await?;
                }
            }
            Frame::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            } => {
                self.update(RemoteUpdate::Resize {
                    rows,
                    cols,
                    cell,
                    at_sequence,
                })
                .await?;
            }
            Frame::Metadata(metadata) => self.update(RemoteUpdate::Metadata(metadata)).await?,
            Frame::Heartbeat { number, .. } => {
                self.heartbeat = number;
                self.acknowledge_at = None;
                self.acknowledged = self.received;
                self.channel
                    .send(&Frame::Ack {
                        received: self.received,
                    })
                    .await?;
            }
            Frame::End(end) => {
                self.ended = true;
                self.input_confirmed = self.input_sent;
                while let Ok(request) = self.commands.try_recv() {
                    if let RemoteRequest::Delivered { reply } = request {
                        self.deliveries.push_back((self.input_sent, reply));
                    }
                }
                self.confirm_deliveries();
                self.update(RemoteUpdate::Ended(end)).await?;
                return Err(Error::Closed);
            }
            Frame::InputAck { offset } => {
                if offset < self.input_confirmed || offset > self.input_sent {
                    return Err(invalid("The host confirmed input that was not sent."));
                }
                self.input_confirmed = offset;
                self.confirm_deliveries();
                self.tell_stalled().await?;
            }
            Frame::ControlResult(ControlResult {
                request_id,
                accepted,
                message,
            }) => {
                if let Some(pending) = self.pending.remove(&request_id) {
                    drop(pending.reply.send(if accepted {
                        Ok(Value::Null)
                    } else {
                        Err(message.map_or_else(
                            || Error::Text(text!("The session's computer refused the request.")),
                            Error::Text,
                        ))
                    }));
                }
            }
            Frame::ControlValue { request_id, value } => {
                if let Some(pending) = self.pending.remove(&request_id) {
                    if pending.read.is_some() {
                        return Err(invalid("A canvas read requires a complete stream."));
                    }
                    drop(pending.reply.send(Ok(value)));
                }
            }
            Frame::CanvasPart {
                request_id,
                more,
                part,
            } => {
                if let std::collections::btree_map::Entry::Occupied(mut entry) =
                    self.pending.entry(request_id)
                {
                    let read = entry
                        .get_mut()
                        .read
                        .as_mut()
                        .ok_or_else(|| invalid("Unexpected canvas answer part."))?;
                    if part.len() > wire::CALL_ANSWER - read.len() {
                        return Err(invalid("A canvas answer exceeds its bound."));
                    }
                    read.extend_from_slice(&part);
                    if !more {
                        let value = wire::unpack_canvas_read(read)?;
                        drop(entry.remove().reply.send(Ok(value)));
                    }
                }
            }
            Frame::PipeData { pipe, more, part } => self.pipe_part(pipe, more, part).await?,
            Frame::PipeClose { pipe } => {
                self.pipes.remove(&pipe);
            }
            Frame::MediaOffer { pipe, flow } => {
                if let Some(open) = self.pipes.get_mut(&pipe) {
                    // The host can offer a flow before the viewer announces its lane.
                    open.video = Video::Offered(flow);
                    if let Some(media) = self.link.as_ref().and_then(|link| link.borrow().clone()) {
                        open.relink(Some(&media));
                    }
                }
            }
            frame @ Frame::PathAnswer { .. } => self.finder.heard(frame),
            Frame::FileArrival(arrival) => self.file_arrival(arrival).await?,
            _ => return Err(invalid("Unsupported terminal host frame.")),
        }
        Ok(())
    }

    async fn offer(
        &mut self,
        file: crate::terminal::SentFile,
        to: FileUse,
        following: bool,
        reply: oneshot::Sender<Result<Option<String>>>,
    ) -> Result<()> {
        if !self.started {
            drop(reply.send(Err(Error::Text(text!(
                "Wait for the terminal snapshot before sending a file."
            )))));
            return Ok(());
        }
        if self.upload.is_some() {
            drop(reply.send(Err(Error::Busy)));
            return Ok(());
        }
        let id = Uuid::now_v7();
        self.channel
            .send(&Frame::File(FileOffer {
                id,
                size: file.bytes.len() as u64,
                sha256: file.sha256(),
                name: file.name.clone(),
                to,
                following,
            }))
            .await?;
        self.upload = Some(Upload::new(id, file, reply, tokio::time::Instant::now()));
        Ok(())
    }

    async fn send_part(&mut self) -> Result<()> {
        let Some(upload) = self.upload.as_mut() else {
            return Ok(());
        };
        let frame = upload.part(tokio::time::Instant::now())?;
        self.channel.send(&frame).await.map(|_| ())
    }

    async fn file_arrival(&mut self, arrival: FileArrival) -> Result<()> {
        let Some(upload) = self
            .upload
            .as_mut()
            .filter(|upload| upload.id == arrival.id)
        else {
            return Ok(());
        };
        let now = tokio::time::Instant::now();
        let total = upload.file.bytes.len() as u64;
        match arrival.step {
            FileStep::Receiving => {
                upload.received(arrival.received, arrival.at, now)?;
                upload.asked = true;
                upload.deadline = now + CONTROL_TIMEOUT;
                if upload.told + PROGRESS_SPACING <= now || arrival.received == total {
                    upload.told = now;
                    self.update(RemoteUpdate::File {
                        sent: arrival.received,
                        total,
                    })
                    .await?;
                }
            }
            FileStep::Done => {
                if let Some(upload) = self.upload.take() {
                    drop(upload.reply.send(Ok(arrival.key)));
                }
            }
            FileStep::Refused => {
                if let Some(upload) = self.upload.take() {
                    drop(upload.reply.send(Err(arrival.message.map_or_else(
                        || Error::Text(text!("The other computer refused the file.")),
                        Error::Text,
                    ))));
                }
            }
        }
        Ok(())
    }

    fn confirm_deliveries(&mut self) {
        while let Some((_, reply)) = self
            .deliveries
            .pop_front_if(|(end, _)| *end <= self.input_confirmed)
        {
            let _told = reply.send(());
        }
    }

    async fn tell_stalled(&mut self) -> Result<()> {
        let waits = self.input_sent > self.input_confirmed || !self.pending.is_empty();
        let stalled = waits && self.late.as_ref().is_some_and(|late| *late.borrow());
        if stalled == self.stalled {
            return Ok(());
        }
        self.stalled = stalled;
        self.update(RemoteUpdate::Stalled(stalled)).await
    }

    async fn tell_path(&mut self) -> Result<()> {
        let path = self
            .path
            .as_ref()
            .map_or(Path::Relay, |path| *path.borrow());
        if path == self.told_path {
            return Ok(());
        }
        self.told_path = path;
        self.update(RemoteUpdate::Direct(path == Path::Direct))
            .await
    }

    async fn update(&mut self, update: RemoteUpdate) -> Result<()> {
        self.updates.send(update).await.map_err(|_| Error::Closed)
    }
}

async fn changed<T: Send + Sync>(watched: &mut Option<watch::Receiver<T>>) -> bool {
    match watched {
        Some(watched) => watched.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
