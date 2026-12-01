use std::collections::{HashMap, VecDeque};

use futures_util::stream::{FuturesOrdered, FuturesUnordered};
use tokio::{sync::watch, task::JoinSet};

use super::{
    channel::{Channel, Transport},
    link::{HostEvent, Hosted, Pipe},
    media,
    pacer::Pacer,
    peers::Media,
    route::{Finder, Role, Route},
    wire::{Accept, ControlResult, End, FileArrival, FileOffer, FileStep, FileUse, Frame, Refuse},
    *,
};
use crate::{
    canvas::{MOST_PIPE_FRAME, PIPE_QUEUE},
    network::{CheckpointCut, HostFile, TerminalStatus},
    terminal::{MOST_FILE_BYTES, SentFile, TerminalMetadata},
    text::Text,
};

const VIEWERS: usize = crate::protocol::TERMINAL_VIEWERS_MOST;
const HEARTBEAT: Duration = Duration::from_secs(15);
const LATE_HEARTBEATS: u32 = 2;
const KEYFRAME_SPACING: Duration = Duration::from_millis(500);
const EXACT_AFTER_QUIET: Duration = Duration::from_secs(1);
const UNCONFIRMED_INPUT: u64 = 256 * 1024;
const STATUS_SPACING: Duration = Duration::from_secs(1);

type Reply = oneshot::Receiver<std::result::Result<Value, Text>>;
type FileAnswer =
    std::pin::Pin<Box<dyn Future<Output = (FileOffer, std::result::Result<Taken, Text>)> + Send>>;

static FILE_MEMORY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4 * MOST_FILE_BYTES);

/// What the session did with a file that a viewer offered.
enum Taken {
    /// It keeps no file of these bytes yet, so the viewer sends them.
    Missing,
    /// With the path of the file that the canvas took.
    Done(Option<String>),
}

impl Taken {
    fn of(answer: &Value) -> Self {
        if answer.get("missing") == Some(&Value::Bool(true)) {
            Self::Missing
        } else {
            Self::Done(answer.get("key").and_then(Value::as_str).map(str::to_owned))
        }
    }
}

struct Receiving {
    offer: FileOffer,
    bytes: Vec<u8>,
    asked: tokio::time::Instant,
    _memory: tokio::sync::SemaphorePermit<'static>,
}
type Inputs = FuturesOrdered<std::pin::Pin<Box<dyn Future<Output = (u64, bool)> + Send>>>;
type Controls = FuturesUnordered<std::pin::Pin<Box<dyn Future<Output = Frame> + Send>>>;

#[derive(Clone)]
struct Admitted {
    user: String,
    device: String,
    key: Vec<u8>,
    cancel: CancellationToken,
}

type Viewers = Arc<std::sync::Mutex<BTreeMap<Uuid, Admitted>>>;

struct Shared {
    reported: Option<TerminalStatus>,
    marked: Option<crate::terminal::Waiting>,
    held: Option<TerminalStatus>,
    due: tokio::time::Instant,
}

impl Shared {
    fn wanted(&self) -> Option<TerminalStatus> {
        self.reported
            .clone()
            .map(|status| status.marked(self.marked))
            .filter(|status| *status != TerminalStatus::default())
    }

    fn waiting(&self) -> bool {
        self.wanted() != self.held
    }

    fn send(&mut self, hosted: &Hosted) {
        self.held = self.wanted();
        hosted.share(self.held.clone());
        self.due = tokio::time::Instant::now() + STATUS_SPACING;
    }
}

pub(super) async fn run(
    network: &BackendClient,
    publication: &Arc<Publication>,
    output: &mut PublicationOutput,
    generation: u64,
) -> Result<()> {
    check_generation(network, generation)?;
    let credentials = network.credentials()?;
    let current = current_publication(network, publication, &credentials).await?;
    close_when_asked(network, publication, &credentials).await?;
    let mut hosted = network.inner.link.host(current.id, current.incarnation_id);
    check_generation(network, generation)?;
    drop(
        publication
            .requests
            .send(HostRequest::ResetPresence {
                owner: Some(credentials.user_id.clone()),
            })
            .await,
    );
    let viewers = Viewers::default();
    let stop = credentials.cancel.child_token();
    let _stop = stop.drop_guard_ref();
    let mut tasks = JoinSet::new();
    let mut trust = tokio::time::interval(TRUST_CHECK);
    trust.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    trust.tick().await;
    let mut attention = publication.attention.clone();
    let mut marking = true;
    let mut shared = Shared {
        reported: None,
        marked: *attention.borrow_and_update(),
        held: None,
        due: tokio::time::Instant::now(),
    };
    let result = async {
        loop {
            check_generation(network, generation)?;
            tokio::select! {
                biased;
                () = publication.cancel.cancelled() => return Ok(()),
                () = network.inner.shutdown.cancelled() => return Ok(()),
                () = publication.refresh.notified() => review(network, publication, &network.credentials()?, &viewers).await?,
                _ = trust.tick() => review(network, publication, &network.credentials()?, &viewers).await?,
                Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
                changed = attention.changed(), if marking => match changed {
                    Ok(()) => shared.marked = *attention.borrow_and_update(),
                    Err(_) => marking = false,
                },
                () = tokio::time::sleep_until(shared.due), if shared.waiting() => shared.send(&hosted),
                event = hosted.events.recv() => match event.ok_or(Error::Closed)? {
                    HostEvent::Refused(error) => return Err(error),
                    HostEvent::AccessChanged => review(network, publication, &network.credentials()?, &viewers).await?,
                    HostEvent::Viewer { pipe, user, device } => {
                        if tasks.len() < VIEWERS * 2 {
                            tasks.spawn(viewer(
                                network.clone(),
                                Arc::clone(publication),
                                network.credentials()?,
                                output.resubscribe(),
                                pipe,
                                (user, device),
                                Arc::clone(&viewers),
                                stop.child_token(),
                            ));
                        }
                    }
                },
                frame = output.recv() => match frame {
                    Ok(PublishedFrame::Closed { .. }) | Err(broadcast::error::RecvError::Closed) => {
                        let _drained = tokio::time::timeout(Duration::from_secs(10), async {
                            while tasks.join_next().await.is_some() {}
                        })
                        .await;
                        publication.cancel.cancel();
                        return Ok(());
                    }
                    Ok(PublishedFrame::Metadata(metadata)) => shared.reported = Some(TerminalStatus::of(&metadata)),
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                },
            }
        }
    }
    .await;
    stop.cancel();
    let _ended = tokio::time::timeout(Duration::from_secs(2), async {
        while tasks.join_next().await.is_some() {}
    })
    .await;
    drop(
        publication
            .requests
            .send(HostRequest::ResetPresence { owner: None })
            .await,
    );
    result
}

async fn current_publication(
    network: &BackendClient,
    publication: &Publication,
    credentials: &Credentials,
) -> Result<SessionDto> {
    let _operation = network.inner.operations.lock().await;
    network.check_credentials(credentials)?;
    let info = publication.info.read().await.clone();
    match network
        .inner
        .http
        .device::<SessionDto>(
            Method::GET,
            &format!("api/sessions/{}", info.session_id),
            credentials,
            None,
        )
        .await
    {
        Ok(dto) => {
            if dto.incarnation_id != info.incarnation_id
                || dto.host_device_id != credentials.keys.device_id
                || dto.owner_user_id != credentials.user_id
            {
                return Err(Error::Stale);
            }
            let local = (info.project_id, info.project_sequence);
            if let Some((project, sequence)) =
                network.project_change(credentials, local, &dto).await
            {
                let mut local = publication.info.write().await;
                if local.project_id != project {
                    local.shared_with.clear();
                }
                local.project_id = project;
                local.project_sequence = sequence;
            }
            *publication.dto.write().await = dto.clone();
            Ok(dto)
        }
        Err(Error::Backend { status: 404, .. }) => {
            network.check_credentials(credentials)?;
            if publication.cancel.is_cancelled() {
                return Err(Error::Stale);
            }
            publication.clear_sharing().await;
            let body = crate::network::backend_client::publication_body(
                &info,
                &credentials.keys.device_id,
                None,
            );
            let dto: SessionDto = network
                .inner
                .http
                .device(Method::POST, "api/sessions", credentials, Some(body))
                .await?;
            *publication.dto.write().await = dto.clone();
            tracing::info!(
                "the server no longer had a session, so it has it again without its sharing"
            );
            Ok(dto)
        }
        Err(error) => Err(error),
    }
}

/// The server's list can only take people away. A person also needs the owner's own choice: a
/// share with them, or the project of the session and a friendship that the owner's devices
/// signed, since the server's list of friends counts for nothing here.
async fn allowed(
    network: &BackendClient,
    publication: &Publication,
    credentials: &Credentials,
    user: &str,
) -> bool {
    if user == credentials.user_id {
        return true;
    }
    let local = publication.info.read().await;
    let published = publication.dto.read().await;
    let listed = published.shared_with.iter().any(|member| member == user);
    let chosen_project = local.project_id.is_some() && local.project_id == published.project_id;
    drop(published);
    let shared = listed && local.shared_with.contains(user);
    drop(local);
    shared || listed && chosen_project && network.signed_friend(credentials, user).await
}

async fn review(
    network: &BackendClient,
    publication: &Publication,
    credentials: &Credentials,
    viewers: &Viewers,
) -> Result<()> {
    let session = publication.info.read().await.session_id;
    match network
        .inner
        .http
        .device::<SessionDto>(
            Method::GET,
            &format!("api/sessions/{session}"),
            credentials,
            None,
        )
        .await
    {
        Ok(dto) => *publication.dto.write().await = dto,
        Err(error) if error.unanswered() => {
            tracing::warn!(%error, "session access check got no answer; it will be tried again");
        }
        Err(error) => return Err(error),
    }
    let connected = viewers
        .lock()
        .map_or_default(|viewers| viewers.values().cloned().collect::<Vec<_>>());
    let mut identities = BTreeMap::new();
    for viewer in connected {
        if !allowed(network, publication, credentials, &viewer.user).await {
            viewer.cancel.cancel();
            continue;
        }
        if !identities.contains_key(&viewer.user) {
            let project = publication.info.read().await.project_id;
            let identity =
                if let Some(project) = project.filter(|_| viewer.user != credentials.user_id) {
                    network
                        .project_identity(credentials, project, &viewer.user)
                        .await
                } else {
                    network.fetch_identity_with(credentials, &viewer.user).await
                };
            identities.insert(viewer.user.clone(), identity);
        }
        match &identities[&viewer.user] {
            Ok(identity) => {
                if identity
                    .devices
                    .get(&viewer.device)
                    .is_none_or(|certificate| certificate.sig_public_key != viewer.key)
                {
                    viewer.cancel.cancel();
                }
            }
            Err(error) if error.unanswered() => {}
            Err(Error::Stale | Error::SignedOut | Error::Closed) => return Err(Error::Stale),
            Err(_) => viewer.cancel.cancel(),
        }
    }
    close_when_asked(network, publication, credentials).await
}

async fn close_when_asked(
    network: &BackendClient,
    publication: &Publication,
    credentials: &Credentials,
) -> Result<()> {
    let dto = publication.dto.read().await.clone();
    let Some(request) = &dto.close_request else {
        return Ok(());
    };
    if publication.closing.load(Ordering::Acquire) {
        return Ok(());
    }
    if allowed(network, publication, credentials, &request.user_id).await
        && !crate::identity::recovery::is_recovery_device(&request.device_id)
    {
        let device = (request.user_id.as_str(), request.device_id.as_str());
        match device_key(network, publication, credentials, device).await {
            Ok(key) => {
                if key.is_some_and(|public| {
                    crate::network::backend_client::close_signature_holds(&dto, &public)
                }) {
                    return close(publication).await;
                }
            }
            Err(error) if error.unanswered() => return Ok(()),
            Err(Error::Stale | Error::SignedOut | Error::Closed) => return Err(Error::Stale),
            Err(_) => {}
        }
    }
    tracing::warn!(session = %dto.id, "a request to close this session did not hold; it was removed");
    network.refuse_close(credentials, &dto).await
}

async fn close(publication: &Publication) -> Result<()> {
    let (reply, response) = oneshot::channel();
    tokio::time::timeout(
        Duration::from_secs(5),
        publication.requests.send(HostRequest::Control {
            connection_id: Uuid::nil(),
            control: TerminalControl::Close,
            authorization: CancellationToken::new(),
            reply,
        }),
    )
    .await
    .map_err(|_| Error::Busy)?
    .map_err(|_| Error::Closed)?;
    publication.closing.store(true, Ordering::Release);
    tokio::spawn(tokio::time::timeout(CONTROL_TIMEOUT, response));
    Ok(())
}

async fn viewer(
    network: BackendClient,
    publication: Arc<Publication>,
    credentials: Credentials,
    output: PublicationOutput,
    pipe: Pipe,
    (user, device): (String, String),
    viewers: Viewers,
    cancel: CancellationToken,
) {
    let channel = pipe.id();
    let result = cancel
        .run_until_cancelled(connect(
            &network,
            &publication,
            &credentials,
            output,
            pipe,
            (user, device),
            &viewers,
            &cancel,
        ))
        .await
        .unwrap_or(Ok(()));
    let admitted = viewers
        .lock()
        .ok()
        .and_then(|mut viewers| viewers.remove(&channel));
    if let Some(admitted) = admitted {
        admitted.cancel.cancel();
        let _outcome = tokio::time::timeout(
            Duration::from_millis(500),
            publication.requests.send(HostRequest::Disconnected {
                connection_id: channel,
            }),
        )
        .await;
    }
    if let Err(error) = result
        && !matches!(error, Error::Closed | Error::Stale)
    {
        tracing::warn!(%error, "a view's connection to the session ended");
    }
}

async fn connect(
    network: &BackendClient,
    publication: &Publication,
    credentials: &Credentials,
    output: PublicationOutput,
    pipe: Pipe,
    (user, device): (String, String),
    viewers: &Viewers,
    cancel: &CancellationToken,
) -> Result<()> {
    let id = pipe.id();
    let keys = network.channel_keys(credentials)?;
    let (route, paths) = Route::new(pipe, Role::Host);
    let mut channel = Channel::accept(route, &keys).await?;
    let key = channel.peer_key()?;
    if let Err(refuse) = admit(
        network,
        publication,
        credentials,
        (&user, &device),
        &key,
        viewers,
    )
    .await
    {
        channel.send(&Frame::Refuse(refuse)).await?;
        channel.close().await;
        return Ok(());
    }
    let info = publication.info.read().await.clone();
    let accept = Frame::Accept(Accept {
        protocol_version: crate::protocol::CHANNEL_VERSION,
        session_id: info.session_id,
        incarnation_id: info.incarnation_id,
        host_device_id: credentials.keys.device_id.clone(),
    });
    if channel.version().is_err() {
        // Send `Accept` anyway so an older viewer can read `protocol_version` and prompt an update.
        channel.send(&accept).await?;
        channel.close().await;
        return Ok(());
    }
    let admitted = Admitted {
        user: user.clone(),
        device: device.clone(),
        key: key.clone(),
        cancel: cancel.clone(),
    };
    if let Ok(mut viewers) = viewers.lock() {
        viewers.insert(id, admitted);
    }
    channel.send(&accept).await?;
    publication
        .requests
        .send(HostRequest::Connected {
            connection_id: id,
            user_id: user.clone(),
        })
        .await
        .map_err(|_| Error::Closed)?;
    let authorization = cancel.child_token();
    let _authorization = authorization.clone().drop_guard();
    let peers = network.peers(credentials).ok();
    let own = user == credentials.user_id;
    let link = paths.link();
    let finder = Finder::host(peers, paths, (key, id, own));
    let (ended, channel) = {
        let mut stream = Stream::new(
            channel,
            output,
            &publication.requests,
            Controller {
                connection: id,
                authorization,
            },
            finder,
            link,
        );
        (stream.serve().await, stream.channel)
    };
    if ended.is_ok() {
        channel.close().await;
    }
    ended
}

fn refuse(code: &str, message: Text) -> Refuse {
    Refuse {
        code: code.to_owned(),
        message,
    }
}

async fn admit(
    network: &BackendClient,
    publication: &Publication,
    credentials: &Credentials,
    (user, device): (&str, &str),
    key: &[u8],
    viewers: &Viewers,
) -> std::result::Result<(), Refuse> {
    if !allowed(network, publication, credentials, user).await {
        return Err(refuse(
            "access",
            text!("This session is not shared with you."),
        ));
    }
    if crate::identity::recovery::is_recovery_device(device) {
        return Err(refuse("access", text!("This device is not approved.")));
    }
    if viewers.lock().is_ok_and(|viewers| viewers.len() >= VIEWERS) {
        return Err(refuse(
            "busy",
            text!("Too many devices are connected to this session."),
        ));
    }
    match device_key(network, publication, credentials, (user, device)).await {
        Ok(Some(approved)) if approved == key => Ok(()),
        Ok(_) => Err(refuse("access", text!("This device is not approved."))),
        Err(Error::Trust(_)) => Err(refuse(
            "access",
            text!("The owner of this session must trust your identity in Friends first."),
        )),
        Err(_) => Err(refuse(
            "busy",
            text!("The session's computer could not check this device. Try again."),
        )),
    }
}

/// The key that the identity of `user` names for `device`. Another member of the session's project
/// is known through the project's key state. Anyone else, the owner included, is known through
/// their own identity, which is read again when the one kept does not name the device: it may have
/// been approved since.
async fn device_key(
    network: &BackendClient,
    publication: &Publication,
    credentials: &Credentials,
    (user, device): (&str, &str),
) -> Result<Option<Vec<u8>>> {
    let key = |identity: crate::identity::pins::VerifiedIdentity| {
        identity
            .devices
            .get(device)
            .map(|certificate| certificate.sig_public_key.clone())
    };
    let project = publication.info.read().await.project_id;
    if let Some(project) = project.filter(|_| user != credentials.user_id) {
        return network
            .project_identity(credentials, project, user)
            .await
            .map(key);
    }
    match network.known_identity(credentials, user).await.map(key)? {
        Some(known) => Ok(Some(known)),
        None => network
            .fetch_identity_with(credentials, user)
            .await
            .map(key),
    }
}

const LEAVING_FRAMES: usize = 64;
const PIPE_PARTS_WAITING: usize = 256;

struct Controller {
    connection: Uuid,
    authorization: CancellationToken,
}

enum Waiting {
    Output {
        sequence: u64,
        bytes: Bytes,
    },
    Resize {
        rows: u16,
        cols: u16,
        cell: crate::terminal::CellPixels,
        at_sequence: u64,
    },
}

#[derive(PartialEq, Eq)]
enum Exact {
    Held,
    Owed,
    Due,
}

enum Captured {
    Cut(CheckpointCut),
    Again,
    Ended(End),
}

enum Leaving {
    Frame { pipe: Uuid, frame: Vec<u8> },
    Closed { pipe: Uuid },
}

struct PipeIn {
    sender: mpsc::Sender<Vec<u8>>,
    filling: Vec<u8>,
}

async fn leave(pipe: Uuid, mut frames: mpsc::Receiver<Vec<u8>>, leaving: mpsc::Sender<Leaving>) {
    while let Some(frame) = frames.recv().await {
        if leaving.send(Leaving::Frame { pipe, frame }).await.is_err() {
            return;
        }
    }
    drop(leaving.send(Leaving::Closed { pipe }).await);
}

struct Stream<'a, T> {
    channel: Channel<T>,
    output: PublicationOutput,
    requests: &'a mpsc::Sender<HostRequest>,
    controller: Controller,
    finder: Finder,
    pacer: Pacer,
    parts: VecDeque<Bytes>,
    waiting: VecDeque<Waiting>,
    waiting_bytes: usize,
    live: bool,
    exact: Exact,
    next_sequence: u64,
    output_at: tokio::time::Instant,
    heard: tokio::time::Instant,
    keyframe_bytes: usize,
    keyframe_at: Option<tokio::time::Instant>,
    metadata: Option<TerminalMetadata>,
    /// The canvas of the newest metadata that showed something new, which goes to the view at
    /// once while `show_now` holds.
    shown: Option<Box<crate::canvas::Canvas>>,
    show_now: bool,
    heartbeat: u32,
    input_offset: u64,
    input_confirmed: u64,
    typed_at: Option<tokio::time::Instant>,
    inputs: Inputs,
    controls: Controls,
    pipes: HashMap<Uuid, PipeIn>,
    pipe_parts: VecDeque<Frame>,
    /// The browser and screen pipes, with their flow of datagrams while the route is direct.
    videos: HashMap<Uuid, Option<media::Flow>>,
    link: watch::Receiver<Option<Media>>,
    leaving: mpsc::Receiver<Leaving>,
    leaving_to: mpsc::Sender<Leaving>,
    file: Option<Receiving>,
    file_answer: Option<FileAnswer>,
}

enum Skip {
    Reached,
    Lost,
    Ended(End),
}

impl<'a, T: Transport> Stream<'a, T> {
    fn new(
        channel: Channel<T>,
        output: PublicationOutput,
        requests: &'a mpsc::Sender<HostRequest>,
        controller: Controller,
        finder: Finder,
        link: watch::Receiver<Option<Media>>,
    ) -> Self {
        let (leaving_to, leaving) = mpsc::channel(LEAVING_FRAMES);
        Self {
            channel,
            output,
            requests,
            controller,
            finder,
            pacer: Pacer::default(),
            parts: VecDeque::new(),
            waiting: VecDeque::new(),
            waiting_bytes: 0,
            live: false,
            exact: Exact::Owed,
            next_sequence: 0,
            output_at: tokio::time::Instant::now(),
            heard: tokio::time::Instant::now(),
            keyframe_bytes: 0,
            keyframe_at: None,
            metadata: None,
            shown: None,
            show_now: false,
            heartbeat: 0,
            input_offset: 0,
            input_confirmed: 0,
            typed_at: None,
            inputs: Inputs::new(),
            controls: Controls::new(),
            pipes: HashMap::new(),
            pipe_parts: VecDeque::new(),
            videos: HashMap::new(),
            link,
            leaving,
            leaving_to,
            file: None,
            file_answer: None,
        }
    }

    async fn serve(&mut self) -> Result<()> {
        let mut heartbeat = tokio::time::interval(HEARTBEAT);
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut metadata = tokio::time::interval(Duration::from_secs(1));
        metadata.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            if let Some(end) = self.advance().await? {
                self.channel.send(&Frame::End(end)).await?;
                return Ok(());
            }
            let idle = self.parts.is_empty() && self.pacer.in_transit() == 0;
            let capture = (!self.live && idle)
                .then(|| self.keyframe_at.map(|at| at + KEYFRAME_SPACING))
                .flatten();
            let exact = (self.exact == Exact::Owed && self.live && idle && self.waiting.is_empty())
                .then(|| {
                    let quiet = self.output_at + EXACT_AFTER_QUIET;
                    self.keyframe_at
                        .map_or(quiet, |at| quiet.max(at + KEYFRAME_SPACING))
                });
            tokio::select! {
                biased;
                () = self.controller.authorization.cancelled() => return Ok(()),
                Some((offset, accepted)) = self.inputs.next(), if !self.inputs.is_empty() => {
                    if !accepted {
                        return Err(Error::Text(text!("The terminal did not accept input from this connection.")));
                    }
                    self.input_confirmed = offset;
                    self.channel.send(&Frame::InputAck { offset }).await?;
                }
                Some(answer) = self.controls.next(), if !self.controls.is_empty() => {
                    self.channel.send(&answer).await?;
                }
                Some(frame) = self.finder.next() => {
                    self.channel.send(&frame).await?;
                }
                answer = async { match self.file_answer.as_mut() { Some(answer) => answer.await, None => std::future::pending().await } }, if self.file_answer.is_some() => {
                    self.file_answer = None;
                    self.file_answered(answer).await?;
                }
                _ = heartbeat.tick() => {
                    if self.heard.elapsed() >= CHANNEL_SILENCE {
                        return Err(invalid("The viewer did not answer."));
                    }
                    self.heartbeat = self.heartbeat.wrapping_add(1);
                    self.channel.send(&Frame::Heartbeat { number: self.heartbeat, next_sequence: self.next_sequence }).await?;
                }
                () = std::future::ready(()), if self.show_now && self.live => {
                    self.show_now = false;
                    if let Some(current) = self.metadata.take() {
                        self.channel.send(&Frame::Metadata(current)).await?;
                        metadata.reset();
                    }
                }
                _ = metadata.tick(), if self.metadata.is_some() && self.live => {
                    if let Some(current) = self.metadata.take() {
                        self.channel.send(&Frame::Metadata(current)).await?;
                    }
                }
                frame = self.channel.receive() => match frame? {
                    Some((frame, _)) => {
                        self.heard = tokio::time::Instant::now();
                        self.received(frame).await?;
                    }
                    None => return Err(Error::Closed),
                },
                published = self.output.recv() => {
                    let mut next = Some(published);
                    for _ in 0..wire::RAW_BATCH_LIMIT {
                        let Some(published) = next.take() else { break };
                        if let Some(end) = self.published(published) {
                            self.drain().await?;
                            self.channel.send(&Frame::End(end)).await?;
                            return Ok(());
                        }
                        next = match self.output.try_recv() {
                            Ok(frame) => Some(Ok(frame)),
                            Err(broadcast::error::TryRecvError::Lagged(missed)) => {
                                Some(Err(broadcast::error::RecvError::Lagged(missed)))
                            }
                            Err(broadcast::error::TryRecvError::Closed) => {
                                Some(Err(broadcast::error::RecvError::Closed))
                            }
                            Err(broadcast::error::TryRecvError::Empty) => None,
                        };
                    }
                }
                Some(left) = self.leaving.recv(), if self.pipe_parts.len() < PIPE_PARTS_WAITING => {
                    self.left(left);
                }
                Ok(()) = self.link.changed() => self.relink(),
                () = async { tokio::time::sleep_until(capture.unwrap_or_else(tokio::time::Instant::now)).await }, if capture.is_some() => {}
                () = async { tokio::time::sleep_until(exact.unwrap_or_else(tokio::time::Instant::now)).await }, if exact.is_some() => {
                    self.live = false;
                    self.exact = Exact::Due;
                }
            }
        }
    }

    async fn advance(&mut self) -> Result<Option<End>> {
        let end = self.advance_terminal().await?;
        if end.is_none() {
            self.send_pipe_parts().await?;
        }
        Ok(end)
    }

    /// Prioritizes terminal output; pipe frames only send within the remaining pacing headroom.
    async fn send_pipe_parts(&mut self) -> Result<()> {
        let typing = self
            .typed_at
            .is_some_and(|at| at.elapsed() < crate::terminal::TYPING);
        while !self.pipe_parts.is_empty()
            && self.parts.is_empty()
            && (!self.live || self.waiting.is_empty())
            && if typing {
                self.pacer.beside_typing()
            } else {
                self.pacer.project()
            }
        {
            let Some(frame) = self.pipe_parts.pop_front() else {
                break;
            };
            let sent = self.channel.send(&frame).await?;
            if frame.carries_output() {
                self.pacer.sent(sent as u64, tokio::time::Instant::now());
            }
        }
        Ok(())
    }

    fn left(&mut self, left: Leaving) {
        match left {
            Leaving::Closed { pipe } => {
                self.pipes.remove(&pipe);
                self.videos.remove(&pipe);
                self.pipe_parts.push_back(Frame::PipeClose { pipe });
            }
            Leaving::Frame { pipe, frame } => {
                let frame = match self.videos.get(&pipe) {
                    Some(Some(flow)) => match flow.take(frame) {
                        Ok(()) => return,
                        Err(frame) => frame,
                    },
                    _ => frame,
                };
                let parts = frame.len().div_ceil(wire::PIPE_PART);
                for (index, part) in frame.chunks(wire::PIPE_PART).enumerate() {
                    self.pipe_parts.push_back(Frame::PipeData {
                        pipe,
                        more: index + 1 < parts,
                        part: Bytes::copy_from_slice(part),
                    });
                }
            }
        }
    }

    /// Sends each video pipe's frames on the connection under the route's lane, or in the
    /// channel while the route is on the relay.
    fn relink(&mut self) {
        let media = self.link.borrow_and_update().clone();
        let pipes: Vec<Uuid> = self.videos.keys().copied().collect();
        for pipe in pipes {
            self.flow(pipe, media.as_ref());
        }
    }

    fn flow(&mut self, pipe: Uuid, media: Option<&Media>) {
        let flow = media
            .zip(self.pipes.get(&pipe))
            .and_then(|(media, open)| media::Flow::start(media, open.sender.clone()));
        if let Some(flow) = &flow {
            self.pipe_parts.push_back(Frame::MediaOffer {
                pipe,
                flow: flow.number,
            });
        }
        self.videos.insert(pipe, flow);
    }

    /// Opens the pipe asynchronously so slow opens do not block terminal output; early viewer
    /// frames wait in the pipe's queue until the pipe is ready.
    fn open_pipe(&mut self, pipe: Uuid, key: String, name: String) {
        if self.pipes.len() >= MOST_PIPES {
            self.pipe_parts.push_back(Frame::PipeClose { pipe });
            return;
        }
        let (sender, mut waiting) = mpsc::channel(PIPE_QUEUE);
        self.pipes.insert(
            pipe,
            PipeIn {
                sender,
                filling: Vec::new(),
            },
        );
        if key == crate::canvas::BROWSER_PIPE || key == crate::canvas::SCREEN_PIPE {
            let media = self.link.borrow().clone();
            self.flow(pipe, media.as_ref());
        }
        let requests = self.requests.clone();
        let leaving = self.leaving_to.clone();
        let connection_id = self.controller.connection;
        tokio::spawn(async move {
            let (reply, response) = oneshot::channel();
            let request = HostRequest::Document {
                connection_id,
                key,
                name,
                reply,
            };
            let ends = match requests.send(request).await {
                Ok(()) => response.await.ok().and_then(std::result::Result::ok),
                Err(_) => None,
            };
            let Some(ends) = ends else {
                drop(leaving.send(Leaving::Closed { pipe }).await);
                return;
            };
            tokio::spawn(leave(pipe, ends.receiver, leaving));
            while let Some(frame) = waiting.recv().await {
                if ends.sender.send(frame).await.is_err() {
                    return;
                }
            }
        });
    }

    fn pipe_part(&mut self, pipe: Uuid, more: bool, part: &Bytes) -> Result<()> {
        let Some(open) = self.pipes.get_mut(&pipe) else {
            return Ok(());
        };
        if open.filling.len() + part.len() > MOST_PIPE_FRAME {
            return Err(invalid("A document frame exceeds its bound."));
        }
        open.filling.extend_from_slice(part);
        if !more
            && open
                .sender
                .try_send(std::mem::take(&mut open.filling))
                .is_err()
        {
            self.pipes.remove(&pipe);
            self.videos.remove(&pipe);
            self.pipe_parts.push_back(Frame::PipeClose { pipe });
        }
        Ok(())
    }

    async fn advance_terminal(&mut self) -> Result<Option<End>> {
        loop {
            if !self.live && self.parts.is_empty() && self.pacer.in_transit() == 0 {
                self.pacer.idle();
                if self
                    .keyframe_at
                    .is_some_and(|at| at.elapsed() < KEYFRAME_SPACING)
                {
                    return Ok(None);
                }
                if let Some(end) = self.capture().await? {
                    return Ok(Some(end));
                }
                if !self.live {
                    return Ok(None);
                }
                continue;
            }
            let ready = !self.parts.is_empty() || (self.live && !self.waiting.is_empty());
            if !ready {
                if self.live {
                    self.pacer.idle();
                } else {
                    self.pacer.blocked();
                }
                return Ok(None);
            }
            if !self.pacer.project() {
                return Ok(None);
            }
            self.send_next().await?;
        }
    }

    async fn send_next(&mut self) -> Result<()> {
        let frame = if let Some(part) = self.parts.pop_front() {
            Frame::Keyframe {
                next_sequence: self.next_sequence,
                more: !self.parts.is_empty(),
                part,
            }
        } else {
            match self.waiting.pop_front() {
                Some(Waiting::Resize {
                    rows,
                    cols,
                    cell,
                    at_sequence,
                }) => Frame::Resize {
                    rows,
                    cols,
                    cell,
                    at_sequence,
                },
                Some(Waiting::Output { sequence, bytes }) => {
                    let limit = wire::OUTPUT_FRAME.min(self.window());
                    let mut size = bytes.len();
                    self.waiting_bytes -= bytes.len();
                    let mut chunks = vec![bytes];
                    while chunks.len() < wire::RAW_BATCH_LIMIT
                        && let Some(Waiting::Output { bytes, .. }) = self.waiting.front()
                        && size + bytes.len() <= limit
                        && let Some(Waiting::Output { bytes, .. }) = self.waiting.pop_front()
                    {
                        size += bytes.len();
                        self.waiting_bytes -= bytes.len();
                        chunks.push(bytes);
                    }
                    self.next_sequence = sequence + chunks.len() as u64;
                    Frame::Output {
                        first_sequence: sequence,
                        chunks,
                    }
                }
                None => return Ok(()),
            }
        };
        let sent = self.channel.send(&frame).await?;
        if frame.carries_output() {
            self.pacer.sent(sent as u64, tokio::time::Instant::now());
        }
        if matches!(frame, Frame::Keyframe { .. }) {
            self.pacer.bulk();
        }
        Ok(())
    }

    async fn cut(&mut self, full: bool) -> Captured {
        self.keyframe_at = Some(tokio::time::Instant::now());
        let marker = Uuid::now_v7();
        let (reply, response) = oneshot::channel();
        let request = HostRequest::Bootstrap {
            request_id: marker,
            history: full,
            image_data_bytes: self.pacer.image_data_bytes(),
            reply,
        };
        if self.requests.try_send(request).is_err() {
            return Captured::Again;
        }
        let cut = match tokio::time::timeout(Duration::from_secs(5), response).await {
            Ok(Ok(Ok(cut))) => cut,
            Ok(Ok(Err(reason))) => {
                tracing::warn!(%reason, "a terminal snapshot for a viewer failed; it will be tried again");
                return Captured::Again;
            }
            _ => return Captured::Again,
        };
        match self.skip(marker) {
            Skip::Reached => Captured::Cut(cut),
            Skip::Lost => Captured::Again,
            Skip::Ended(end) => Captured::Ended(end),
        }
    }

    async fn capture(&mut self) -> Result<Option<End>> {
        let full = self.exact == Exact::Due
            || (self.keyframe_bytes > 0 && self.keyframe_bytes <= self.window() / 2);
        let cut = match self.cut(full).await {
            Captured::Cut(cut) => cut,
            Captured::Again => return Ok(None),
            Captured::Ended(end) => return Ok(Some(end)),
        };
        self.parts = wire::snapshot_parts(&cut.checkpoint)?.into();
        if full {
            self.keyframe_bytes = self.parts.iter().map(Bytes::len).sum();
        }
        self.next_sequence = cut.next_sequence;
        self.waiting.clear();
        self.waiting_bytes = 0;
        self.metadata = None;
        self.show_now = false;
        self.live = true;
        self.exact = if full { Exact::Held } else { Exact::Owed };
        Ok(None)
    }

    fn skip(&mut self, marker: Uuid) -> Skip {
        loop {
            match self.output.try_recv() {
                Ok(PublishedFrame::BootstrapBarrier { request_id }) if request_id == marker => {
                    return Skip::Reached;
                }
                Ok(PublishedFrame::Closed {
                    reason,
                    final_sequence,
                }) => {
                    return Skip::Ended(End {
                        final_sequence,
                        reason,
                    });
                }
                Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => {}
                Err(_) => return Skip::Lost,
            }
        }
    }

    fn window(&self) -> usize {
        usize::try_from(self.pacer.window()).unwrap_or(usize::MAX)
    }

    fn behind(&mut self) {
        self.live = false;
        self.waiting.clear();
        self.waiting_bytes = 0;
    }

    fn published(
        &mut self,
        published: std::result::Result<PublishedFrame, broadcast::error::RecvError>,
    ) -> Option<End> {
        match published {
            Ok(PublishedFrame::Metadata(current)) => {
                if !crate::canvas::shows_alike(current.canvas.as_deref(), self.shown.as_deref()) {
                    self.shown.clone_from(&current.canvas);
                    self.show_now = true;
                }
                self.metadata = Some(current);
            }
            Ok(PublishedFrame::BootstrapBarrier { .. }) => {}
            Ok(PublishedFrame::Raw { sequence, bytes }) => {
                if !self.live {
                    return None;
                }
                let expected = self.next_waiting();
                if sequence < expected {
                    return None;
                }
                if sequence != expected {
                    self.behind();
                    return None;
                }
                self.output_at = tokio::time::Instant::now();
                // Only the output that already waits counts: one write of a program can be larger
                // than the window, and if it never went out, the window could never grow past it.
                if self.waiting_bytes > self.window() {
                    self.behind();
                    return None;
                }
                self.waiting_bytes += bytes.len();
                self.waiting.push_back(Waiting::Output { sequence, bytes });
            }
            Ok(PublishedFrame::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            }) => {
                if self.live && at_sequence >= self.next_waiting() {
                    self.waiting.push_back(Waiting::Resize {
                        rows,
                        cols,
                        cell,
                        at_sequence,
                    });
                }
            }
            Ok(PublishedFrame::Closed {
                reason,
                final_sequence,
            }) => {
                return Some(End {
                    final_sequence,
                    reason,
                });
            }
            Err(broadcast::error::RecvError::Lagged(_)) => self.behind(),
            Err(broadcast::error::RecvError::Closed) => {
                return Some(End {
                    final_sequence: self.next_sequence,
                    reason: text!("The session closed."),
                });
            }
        }
        None
    }

    fn next_waiting(&self) -> u64 {
        self.waiting
            .iter()
            .rev()
            .find_map(|waiting| match waiting {
                Waiting::Output { sequence, .. } => Some(sequence + 1),
                Waiting::Resize { .. } => None,
            })
            .unwrap_or(self.next_sequence)
    }

    async fn drain(&mut self) -> Result<()> {
        while !self.parts.is_empty() || (self.live && !self.waiting.is_empty()) {
            self.send_next().await?;
        }
        Ok(())
    }

    async fn received(&mut self, frame: Frame) -> Result<()> {
        match frame {
            Frame::Ack { received } => self
                .pacer
                .acknowledge(received, tokio::time::Instant::now())?,
            Frame::Refresh => {
                if self.exact == Exact::Held {
                    self.exact = Exact::Owed;
                }
                self.behind();
            }
            Frame::Input {
                offset,
                heartbeat,
                bytes,
            } => {
                if offset != self.input_offset
                    || self.input_offset - self.input_confirmed > UNCONFIRMED_INPUT
                {
                    return Err(invalid("Terminal input is out of order."));
                }
                if self.heartbeat.wrapping_sub(heartbeat) > LATE_HEARTBEATS {
                    return Err(Error::Text(text!(
                        "Your typing arrived too late, and the session's computer did not use it."
                    )));
                }
                self.input_offset += bytes.len() as u64;
                self.typed_at = Some(tokio::time::Instant::now());
                let end = self.input_offset;
                let response = self
                    .submit(TerminalControl::Input {
                        bytes: bytes.to_vec(),
                    })
                    .await?;
                self.inputs.push_back(Box::pin(async move {
                    (end, matches!(response.await, Ok(Ok(_))))
                }));
            }
            Frame::Control {
                request_id,
                control,
            } => {
                if self.controls.len() >= 64 {
                    return Err(Error::Busy);
                }
                let answers = matches!(control, TerminalControl::Canvas { .. });
                let response = self.submit(control).await?;
                let authorization = self.controller.authorization.clone();
                self.controls.push(Box::pin(async move {
                    let confirmed = authorization
                        .run_until_cancelled(tokio::time::timeout(CONTROL_TIMEOUT, response))
                        .await;
                    let result = match confirmed {
                        None => Err(text!("This connection to the session is no longer authorized.")),
                        Some(Ok(Ok(result))) => result,
                        Some(_) => Err(text!(
                            "The session did not confirm the operation, and Kodosi did not send it again."
                        )),
                    };
                    match result {
                        Ok(value) if answers && wire::answer_fits(&value) => {
                            Frame::ControlValue { request_id, value }
                        }
                        Ok(_) if answers => Frame::ControlResult(ControlResult {
                            request_id,
                            accepted: false,
                            message: Some(text!("The answer does not fit one message.")),
                        }),
                        result => Frame::ControlResult(ControlResult {
                            request_id,
                            accepted: result.is_ok(),
                            message: result.err(),
                        }),
                    }
                }));
            }
            Frame::PipeOpen { pipe, key, name } => self.open_pipe(pipe, key, name),
            Frame::PipeData { pipe, more, part } => self.pipe_part(pipe, more, &part)?,
            Frame::PipeClose { pipe } => {
                self.pipes.remove(&pipe);
                self.videos.remove(&pipe);
            }
            frame @ Frame::PathOffer { .. } => self.finder.heard(frame),
            Frame::File(offer) => self.offered(offer).await?,
            Frame::FilePart { id, offset, bytes } => self.part(id, offset, &bytes).await?,
            _ => return Err(invalid("Unsupported terminal viewer frame.")),
        }
        Ok(())
    }

    /// Replaces any in-flight file transfer; a viewer only sends a new offer after abandoning the
    /// previous one.
    async fn offered(&mut self, offer: FileOffer) -> Result<()> {
        let digest = crate::hex::hash_from_hex(&offer.sha256)
            .filter(|_| {
                offer.size <= MOST_FILE_BYTES as u64 && crate::terminal::is_file_name(&offer.name)
            })
            .ok_or_else(|| invalid("The file offer is not valid."))?;
        self.file = None;
        self.file_answer = None;
        if offer.to != FileUse::Paste {
            return self.file_answered((offer, Ok(Taken::Missing))).await;
        }
        let reply = self
            .submit_file(
                HostFile::Known {
                    name: offer.name.clone(),
                    size: offer.size,
                    digest,
                },
                &offer,
            )
            .await?;
        self.file_answer = Some(Box::pin(async move {
            let known = match tokio::time::timeout(CONTROL_TIMEOUT, reply).await {
                Ok(Ok(Ok(answer))) => Ok(Taken::of(&answer)),
                Ok(Ok(Err(message))) => Err(message),
                _ => Err(text!("The session did not take the file.")),
            };
            (offer, known)
        }));
        Ok(())
    }

    async fn part(&mut self, id: Uuid, offset: u64, bytes: &[u8]) -> Result<()> {
        let Some(receiving) = self
            .file
            .as_mut()
            .filter(|receiving| receiving.offer.id == id && offset == receiving.bytes.len() as u64)
        else {
            return Err(invalid("A file part arrived out of order."));
        };
        if offset + bytes.len() as u64 > receiving.offer.size {
            return Err(invalid("A file part exceeds its file."));
        }
        receiving.bytes.extend_from_slice(bytes);
        let received = receiving.bytes.len() as u64;
        self.channel
            .send(&Frame::FileArrival(FileArrival {
                id,
                received,
                at: u64::try_from(receiving.asked.elapsed().as_micros()).unwrap_or(u64::MAX),
                step: FileStep::Receiving,
                message: None,
                key: None,
            }))
            .await?;
        if received == receiving.offer.size
            && let Some(receiving) = self.file.take()
        {
            self.arrived(receiving).await?;
        }
        Ok(())
    }

    async fn arrived(&mut self, receiving: Receiving) -> Result<()> {
        let Receiving {
            offer,
            bytes,
            _memory: memory,
            ..
        } = receiving;
        let file = SentFile::new(Bytes::from(bytes), offer.name.clone())
            .ok()
            .filter(|file| file.sha256() == offer.sha256);
        let Some(file) = file else {
            let damaged = Err(text!("The file arrived damaged. Send it again."));
            self.file_answer = Some(Box::pin(std::future::ready((offer, damaged))));
            return Ok(());
        };
        let reply = self.submit_file(HostFile::Whole(file), &offer).await?;
        self.file_answer = Some(Box::pin(async move {
            let taken = match tokio::time::timeout(CONTROL_TIMEOUT, reply).await {
                Ok(Ok(Ok(answer))) => match Taken::of(&answer) {
                    Taken::Missing => Err(text!("The session did not take the file.")),
                    done @ Taken::Done(_) => Ok(done),
                },
                Ok(Ok(Err(message))) => Err(message),
                _ => Err(text!("The session did not take the file.")),
            };
            drop(memory);
            (offer, taken)
        }));
        Ok(())
    }

    async fn file_answered(
        &mut self,
        (offer, answer): (FileOffer, std::result::Result<Taken, Text>),
    ) -> Result<()> {
        let (id, size) = (offer.id, offer.size);
        let arrival = move |step, message: Option<Text>, key: Option<String>| {
            Frame::FileArrival(FileArrival {
                id,
                received: if step == FileStep::Done { size } else { 0 },
                at: 0,
                step,
                message,
                key,
            })
        };
        let frame = match answer {
            Ok(Taken::Done(key)) => arrival(FileStep::Done, None, key),
            Err(message) => arrival(FileStep::Refused, Some(message), None),
            Ok(Taken::Missing) => {
                let memory = u32::try_from(offer.size)
                    .ok()
                    .and_then(|size| FILE_MEMORY.try_acquire_many(size).ok());
                match memory {
                    Some(memory) => {
                        self.file = Some(Receiving {
                            bytes: Vec::with_capacity(
                                usize::try_from(offer.size).unwrap_or_default(),
                            ),
                            offer,
                            asked: tokio::time::Instant::now(),
                            _memory: memory,
                        });
                        if size == 0
                            && let Some(receiving) = self.file.take()
                        {
                            return self.arrived(receiving).await;
                        }
                        arrival(FileStep::Receiving, None, None)
                    }
                    None => arrival(
                        FileStep::Refused,
                        Some(text!(
                            "The other computer is receiving other files. Send it again in a moment."
                        )),
                        None,
                    ),
                }
            }
        };
        self.channel.send(&frame).await.map(|_| ())
    }

    #[expect(
        clippy::needless_pass_by_ref_mut,
        reason = "exclusive borrow keeps the non-Sync pending futures Send across the await"
    )]
    async fn submit_file(&mut self, file: HostFile, offer: &FileOffer) -> Result<Reply> {
        let (reply, response) = oneshot::channel();
        tokio::time::timeout(
            Duration::from_secs(5),
            self.requests.send(HostRequest::File {
                authorization: self.controller.authorization.clone(),
                file,
                to: offer.to,
                following: offer.following,
                reply,
            }),
        )
        .await
        .map_err(|_| Error::Busy)?
        .map_err(|_| Error::Closed)?;
        Ok(response)
    }

    #[expect(
        clippy::needless_pass_by_ref_mut,
        reason = "exclusive borrow keeps the non-Sync pending futures Send across the await"
    )]
    async fn submit(&mut self, control: TerminalControl) -> Result<Reply> {
        let (reply, response) = oneshot::channel();
        tokio::time::timeout(
            Duration::from_secs(5),
            self.requests.send(HostRequest::Control {
                connection_id: self.controller.connection,
                control,
                authorization: self.controller.authorization.clone(),
                reply,
            }),
        )
        .await
        .map_err(|_| Error::Busy)?
        .map_err(|_| Error::Closed)?;
        Ok(response)
    }
}

#[cfg(test)]
mod tests;
