use std::{
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};

use bytes::Bytes;
use futures_util::{FutureExt as _, StreamExt as _, stream::FuturesUnordered};
use serde_json::Value;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch},
    task::JoinHandle,
};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};
use uuid::Uuid;

use super::subscribers::{DATA_BYTES, DATA_CAPACITY, MAX_RAW_BYTES, Subscribers};
use super::validation::validate_terminal_checkpoint;
use super::{
    CellPixels, Checkpoint, ControlFrame, DataFrame, Picture, SentFile, SessionChange,
    Subscription, TerminalPixelGeometry, TerminalSize,
};
use crate::{
    Error, Result,
    network::{
        CONTROL_TIMEOUT, CheckpointCut, FileUse, RECONNECT_WAIT, RemoteConnection, RemoteControl,
        RemoteUpdate, TerminalControl, TerminalEnd,
    },
    protocol::FileState,
    text::Text,
};

const CONTROL_CAPACITY: usize = 64;
const FILES_WAITING: usize = 8;
const INPUT_BUDGET: usize = 4 * 1024 * 1024;
const BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(5);
const INITIAL_CHECKPOINT_MAX_AGE: Duration = Duration::from_secs(30);
const MERGED_INPUT_BYTES: usize = 64 * 1024;
const LOOK_AGAIN: Duration = Duration::from_millis(100);

#[derive(Clone)]
pub(crate) struct RemoteTerminal {
    requests: mpsc::Sender<Request>,
    cancellation: CancellationToken,
    input_budget: Arc<Semaphore>,
    link: Arc<AtomicU8>,
    hidden: watch::Sender<bool>,
    stalled: Arc<AtomicBool>,
    direct: Arc<AtomicBool>,
    pub incarnation_id: Uuid,
    pub instance_id: Uuid,
}

enum Request {
    Reconnected(Box<RemoteConnection>),
    Subscribe(oneshot::Sender<Result<Subscription>>),
    Checkpoint {
        connection: Uuid,
        reply: oneshot::Sender<Result<CheckpointCut>>,
    },
    Unsubscribe(Uuid),
    Control(QueuedControl),
    Canvas {
        request: crate::canvas::CanvasRequest,
        reply: oneshot::Sender<Result<Value>>,
    },
    Document {
        pipe: Uuid,
        key: String,
        name: String,
        reply: oneshot::Sender<Result<crate::canvas::PipeEnds>>,
    },
    Files {
        files: Vec<Outgoing>,
        reply: oneshot::Sender<Result<()>>,
    },
}

struct Outgoing {
    file: SentFile,
    to: FileUse,
    following: bool,
    shown: Option<String>,
    done: Option<oneshot::Sender<Result<String>>>,
}

impl Outgoing {
    fn is(&self, file: &SentFile, to: FileUse) -> bool {
        self.to == to && self.file.digest == file.digest && self.file.name == file.name
    }
}

struct QueuedControl {
    connection: Option<Uuid>,
    control: TerminalControl,
    reply: Option<oneshot::Sender<Result<Value>>>,
    budget: Option<OwnedSemaphorePermit>,
    returning: bool,
}

impl RemoteTerminal {
    pub(crate) fn spawn(
        connection: RemoteConnection,
        changes: mpsc::Sender<SessionChange>,
    ) -> Self {
        let incarnation_id = connection.session.incarnation_id;
        let instance_id = Uuid::now_v7();
        let (requests, receiver) = mpsc::channel(CONTROL_CAPACITY);
        let cancellation = CancellationToken::new();
        let input_budget = Arc::new(Semaphore::new(INPUT_BUDGET));
        let link = Arc::new(AtomicU8::new(Link::Open as u8));
        let (hidden, hidden_seen) = watch::channel(false);
        let stalled = Arc::new(AtomicBool::new(false));
        let direct = Arc::new(AtomicBool::new(false));
        let terminal = Self {
            requests,
            cancellation: cancellation.clone(),
            input_budget,
            link: Arc::clone(&link),
            hidden,
            stalled: Arc::clone(&stalled),
            direct: Arc::clone(&direct),
            incarnation_id,
            instance_id,
        };
        let mut actor = RemoteActor::new(
            connection,
            receiver,
            cancellation,
            changes,
            instance_id,
            hidden_seen,
        );
        actor.shared_link = link;
        actor.stalled = stalled;
        actor.direct = direct;
        tokio::spawn(actor.run());
        terminal
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.cancellation.is_cancelled() || self.requests.is_closed()
    }

    pub(crate) fn is_interrupted(&self) -> bool {
        self.link.load(Ordering::Acquire) != Link::Open as u8
    }

    pub(crate) fn is_stalled(&self) -> bool {
        self.stalled.load(Ordering::Acquire)
    }

    pub(crate) fn is_direct(&self) -> bool {
        self.direct.load(Ordering::Acquire)
    }

    pub(crate) fn is_paused(&self) -> bool {
        let link = self.link.load(Ordering::Acquire);
        link == Link::Paused as u8 || link == Link::Waking as u8
    }

    pub(crate) fn show(&self, shown: bool) {
        self.hidden
            .send_if_modified(|hidden| std::mem::replace(hidden, !shown) == shown);
    }

    pub(crate) fn resume(&self, connection: RemoteConnection) -> bool {
        self.send(Request::Reconnected(Box::new(connection)))
            .is_ok()
    }

    pub(crate) fn subscribe(&self) -> impl Future<Output = Result<Subscription>> + Send + use<> {
        let (reply, result) = oneshot::channel();
        wait_for(
            self.send(Request::Subscribe(reply)),
            result,
            BOOTSTRAP_TIMEOUT + Duration::from_secs(1),
        )
    }

    pub(crate) fn checkpoint(
        &self,
        connection: Uuid,
    ) -> impl Future<Output = Result<CheckpointCut>> + Send + use<> {
        let (reply, result) = oneshot::channel();
        wait_for(
            self.send(Request::Checkpoint { connection, reply }),
            result,
            BOOTSTRAP_TIMEOUT + Duration::from_secs(1),
        )
    }

    pub(crate) fn unsubscribe(&self, connection: Uuid) {
        drop(self.send(Request::Unsubscribe(connection)));
    }

    pub(crate) fn write_input(
        &self,
        connection: Uuid,
        bytes: Bytes,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, result) = oneshot::channel();
        let admission = self.queue_input(Some(connection), bytes, Some(reply));
        async move {
            wait_for(admission, result, CONTROL_TIMEOUT)
                .await
                .map(|_| ())
        }
    }

    #[cfg(test)]
    pub(crate) fn input(&self, connection: Uuid, bytes: Bytes) -> Result<()> {
        self.queue_input(Some(connection), bytes, None)
    }

    pub(crate) fn read(
        &self,
        history: bool,
    ) -> impl Future<Output = Result<String>> + Send + use<> {
        let subscribing = self.subscribe();
        let terminal = self.clone();
        async move {
            let subscription = subscribing.await?;
            let policy = ghostty_vt::TerminalPolicy {
                console: subscription.checkpoint.console,
            };
            let text =
                ghostty_vt::Terminal::from_snapshot(subscription.checkpoint.snapshot(), policy)
                    .and_then(|mut restored| restored.text(history))
                    .map_err(|error| Error::Other(error.to_string()));
            terminal.unsubscribe(subscription.connection_id);
            text
        }
    }

    pub(crate) fn send_input(
        &self,
        bytes: Bytes,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, result) = oneshot::channel();
        let admission = self.queue_input(None, bytes, Some(reply));
        async move {
            wait_for(admission, result, CONTROL_TIMEOUT)
                .await
                .map(|_| ())
        }
    }

    fn queue_input(
        &self,
        connection: Option<Uuid>,
        bytes: Bytes,
        reply: Option<oneshot::Sender<Result<Value>>>,
    ) -> Result<()> {
        if bytes.len() > super::TERMINAL_INPUT_MAX_BYTES {
            return Err(Error::Invalid("terminal input exceeds 1 MiB".to_owned()));
        }
        let count = u32::try_from(bytes.len()).map_err(|_| Error::Busy)?;
        let budget = Arc::clone(&self.input_budget)
            .try_acquire_many_owned(count)
            .map_err(|_| Error::Busy)?;
        self.send(Request::Control(QueuedControl {
            connection,
            control: TerminalControl::Input {
                bytes: bytes.into(),
            },
            reply,
            budget: Some(budget),
            returning: false,
        }))
    }

    pub(crate) fn control(
        &self,
        connection: Option<Uuid>,
        control: TerminalControl,
    ) -> impl Future<Output = Result<Value>> + Send + use<> {
        self.send_control(connection, control, false)
    }

    pub(crate) fn focus(
        &self,
        connection: Uuid,
        focused: bool,
        returning: bool,
    ) -> impl Future<Output = Result<Value>> + Send + use<> {
        self.send_control(
            Some(connection),
            TerminalControl::Focus { focused },
            returning,
        )
    }

    fn send_control(
        &self,
        connection: Option<Uuid>,
        control: TerminalControl,
        returning: bool,
    ) -> impl Future<Output = Result<Value>> + Send + use<> {
        let (reply, result) = oneshot::channel();
        let admission = if matches!(control, TerminalControl::Input { .. }) {
            Err(Error::Invalid(
                "Raw input requires a terminal subscription.".to_owned(),
            ))
        } else {
            self.send(Request::Control(QueuedControl {
                connection,
                control,
                reply: Some(reply),
                budget: None,
                returning,
            }))
        };
        wait_for(admission, result, CONTROL_TIMEOUT)
    }

    pub(crate) fn canvas(
        &self,
        request: crate::canvas::CanvasRequest,
    ) -> impl Future<Output = Result<Value>> + Send + use<> {
        let (reply, result) = oneshot::channel();
        wait_for(
            self.send(Request::Canvas { request, reply }),
            result,
            CONTROL_TIMEOUT,
        )
    }

    pub(crate) fn document(
        &self,
        pipe: Uuid,
        key: String,
        name: String,
    ) -> impl Future<Output = Result<crate::canvas::PipeEnds>> + Send + use<> {
        let (reply, result) = oneshot::channel();
        wait_for(
            self.send(Request::Document {
                pipe,
                key,
                name,
                reply,
            }),
            result,
            CONTROL_TIMEOUT,
        )
    }

    pub(crate) fn paste_picture(
        &self,
        picture: Picture,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        self.send_files(vec![Outgoing {
            file: picture.into_file(),
            to: FileUse::Paste,
            following: false,
            shown: None,
            done: None,
        }])
    }

    pub(crate) fn paste_files(
        &self,
        files: Vec<SentFile>,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        self.send_files(
            files
                .into_iter()
                .enumerate()
                .map(|(index, file)| Outgoing {
                    shown: Some(file.name.clone()),
                    file,
                    to: FileUse::Paste,
                    following: index > 0,
                    done: None,
                })
                .collect(),
        )
    }

    pub(crate) fn attach(
        &self,
        file: SentFile,
        to: FileUse,
    ) -> impl Future<Output = Result<String>> + Send + use<> {
        let (done, attached) = oneshot::channel();
        let queued = self.send_files(vec![Outgoing {
            shown: Some(file.name.clone()),
            file,
            to,
            following: false,
            done: Some(done),
        }]);
        async move {
            queued.await?;
            attached.await.unwrap_or(Err(Error::Stale))
        }
    }

    fn send_files(&self, files: Vec<Outgoing>) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, result) = oneshot::channel();
        wait_for(
            self.send(Request::Files { files, reply }),
            result,
            CONTROL_TIMEOUT,
        )
    }

    pub(crate) fn disconnect(&self) {
        self.cancellation.cancel();
    }

    fn send(&self, request: Request) -> Result<()> {
        if self.is_closed() {
            return Err(Error::Stopped);
        }
        self.requests
            .try_send(request)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Stopped,
            })
    }
}

async fn wait_for<T>(
    admission: Result<()>,
    reply: oneshot::Receiver<Result<T>>,
    timeout: Duration,
) -> Result<T> {
    admission?;
    tokio::time::timeout(timeout, reply)
        .await
        .map_err(|_| {
            Error::Text(text!(
                "The session's computer did not confirm the request, and Kodosi did not send it again."
            ))
        })?
        .map_err(|_| Error::Stopped)?
}

enum CaptureReply {
    Subscribe(oneshot::Sender<Result<Subscription>>),
    Checkpoint {
        connection: Uuid,
        reply: oneshot::Sender<Result<CheckpointCut>>,
    },
}

impl CaptureReply {
    fn is_closed(&self) -> bool {
        match self {
            Self::Subscribe(reply) => reply.is_closed(),
            Self::Checkpoint { reply, .. } => reply.is_closed(),
        }
    }

    fn poll_closed(&mut self, context: &mut Context<'_>) -> Poll<()> {
        match self {
            Self::Subscribe(reply) => reply.poll_closed(context),
            Self::Checkpoint { reply, .. } => reply.poll_closed(context),
        }
    }

    fn reject(self, error: Error) {
        match self {
            Self::Subscribe(reply) => {
                drop(reply.send(Err(error)));
            }
            Self::Checkpoint { reply, .. } => {
                drop(reply.send(Err(error)));
            }
        }
    }
}

struct PendingCapture {
    reply: CaptureReply,
    minimum_cut: u64,
    deadline: tokio::time::Instant,
}

fn abandoned(pending: &mut [PendingCapture], context: &mut Context<'_>) -> Poll<()> {
    if pending
        .iter_mut()
        .any(|waiting| waiting.reply.poll_closed(context).is_ready())
    {
        Poll::Ready(())
    } else {
        Poll::Pending
    }
}

struct RequestedResize {
    control: TerminalControl,
    taken_turn: u64,
}

impl RequestedResize {
    fn size(&self) -> Option<(u16, u16)> {
        match self.control {
            TerminalControl::Resize { rows, cols, .. } => Some((rows, cols)),
            _ => None,
        }
    }
}

struct Sending {
    file: Outgoing,
    total: u64,
    result: Pin<Box<dyn Future<Output = crate::network::Result<Option<String>>> + Send>>,
}

struct InFlight {
    result: Pin<Box<dyn Future<Output = crate::network::Result<Value>> + Send>>,
    replies: Vec<oneshot::Sender<Result<Value>>>,
    input: bool,
    delivers: bool,
    focus: Option<bool>,
    resize_owner: Option<(Uuid, CancellationToken)>,
    _budgets: Vec<OwnedSemaphorePermit>,
}

enum Step {
    Next,
    Failed(Text),
    Stop(Text),
    Ended(TerminalEnd),
}

impl From<Result<()>> for Step {
    fn from(outcome: Result<()>) -> Self {
        outcome.map_or_else(|error| Self::Failed(error.text()), |()| Self::Next)
    }
}

fn reconnecting() -> Text {
    text!("The connection to the other computer is not back yet, so Kodosi did not send this.")
}

fn reject(request: Request, error: Error) {
    match request {
        Request::Canvas { reply, .. } => drop(reply.send(Err(error))),
        Request::Document { reply, .. } => drop(reply.send(Err(error))),
        _ => {}
    }
}

fn wakes(request: &Request) -> bool {
    match request {
        Request::Control(queued) => !matches!(
            queued.control,
            TerminalControl::Resize { .. } | TerminalControl::Focus { .. }
        ),
        Request::Subscribe(_)
        | Request::Checkpoint { .. }
        | Request::Canvas { .. }
        | Request::Document { .. }
        | Request::Files { .. } => true,
        Request::Reconnected(_) | Request::Unsubscribe(_) => false,
    }
}

#[derive(Default)]
struct Recent {
    frames: VecDeque<DataFrame>,
    bytes: usize,
}

impl Recent {
    fn push(&mut self, frame: DataFrame) {
        self.bytes += frame.bytes.len();
        self.frames.push_back(frame);
        while (self.frames.len() > DATA_CAPACITY || self.bytes > DATA_BYTES)
            && let Some(oldest) = self.frames.pop_front()
        {
            self.bytes -= oldest.bytes.len();
        }
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.bytes = 0;
    }

    fn reaches(&self, cut: u64) -> bool {
        self.frames
            .front()
            .is_some_and(|frame| frame.sequence <= cut)
    }

    fn since(&self, cut: u64) -> Vec<DataFrame> {
        self.frames
            .iter()
            .filter(|frame| frame.sequence >= cut)
            .cloned()
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Link {
    Open,
    Lost,
    Paused,
    Waking,
}

struct RemoteActor {
    connection: RemoteConnection,
    controls: RemoteControl,
    requests: mpsc::Receiver<Request>,
    cancellation: CancellationToken,
    changes: mpsc::Sender<SessionChange>,
    instance_id: Uuid,
    subscribers: Subscribers,
    pending: Vec<PendingCapture>,
    metadata: Option<super::TerminalMetadata>,
    capture_requested: bool,
    capture_asked: tokio::time::Instant,
    next_sequence: Option<u64>,
    delivered: u64,
    recent: Recent,
    grid: Option<(TerminalSize, CellPixels)>,
    last_resize: Option<u64>,
    future_checkpoint: Option<CheckpointCut>,
    initial_checkpoint: Option<(CheckpointCut, tokio::time::Instant)>,
    resyncing: bool,
    shared_link: Arc<AtomicU8>,
    hidden: watch::Receiver<bool>,
    stalled: Arc<AtomicBool>,
    direct: Arc<AtomicBool>,
    told_route: (bool, bool),
    link: Link,
    held: VecDeque<Request>,
    carrying: FuturesUnordered<JoinHandle<()>>,
    leaving: FuturesUnordered<WaitForCancellationFutureOwned>,
    queued: VecDeque<QueuedControl>,
    in_flight: Option<InFlight>,
    focused: HashSet<Uuid>,
    confirmed_focus: bool,
    resize_owner: Option<(Uuid, CancellationToken)>,
    requested: HashMap<Uuid, RequestedResize>,
    claiming: Option<Uuid>,
    returning: HashSet<Uuid>,
    typed_at: Option<tokio::time::Instant>,
    lost_at: Option<tokio::time::Instant>,
    files: VecDeque<Outgoing>,
    sending: Option<Sending>,
}

impl RemoteActor {
    fn new(
        connection: RemoteConnection,
        requests: mpsc::Receiver<Request>,
        cancellation: CancellationToken,
        changes: mpsc::Sender<SessionChange>,
        instance_id: Uuid,
        hidden: watch::Receiver<bool>,
    ) -> Self {
        let controls = connection.control_handle();
        Self {
            connection,
            controls,
            requests,
            cancellation,
            changes,
            instance_id,
            subscribers: Subscribers::default(),
            pending: Vec::new(),
            metadata: None,
            capture_requested: false,
            capture_asked: tokio::time::Instant::now(),
            next_sequence: None,
            delivered: 0,
            recent: Recent::default(),
            grid: None,
            last_resize: None,
            future_checkpoint: None,
            initial_checkpoint: None,
            resyncing: false,
            shared_link: Arc::new(AtomicU8::new(Link::Open as u8)),
            hidden,
            stalled: Arc::new(AtomicBool::new(false)),
            direct: Arc::new(AtomicBool::new(false)),
            told_route: (false, false),
            link: Link::Open,
            held: VecDeque::new(),
            carrying: FuturesUnordered::new(),
            leaving: FuturesUnordered::new(),
            queued: VecDeque::new(),
            in_flight: None,
            focused: HashSet::new(),
            confirmed_focus: false,
            resize_owner: None,
            requested: HashMap::new(),
            claiming: None,
            returning: HashSet::new(),
            typed_at: None,
            lost_at: None,
            files: VecDeque::new(),
            sending: None,
        }
    }

    fn reset(&mut self) {
        if let Some(next) = self.next_sequence.take() {
            self.delivered = next;
        }
        self.recent.clear();
        self.future_checkpoint = None;
        self.initial_checkpoint = None;
        self.last_resize = None;
        self.resyncing = true;
    }

    async fn interrupt(&mut self, reason: Text) -> Option<Text> {
        self.subscribers.prune();
        if self.subscribers.is_empty() {
            return Some(reason);
        }
        self.set_link(Link::Lost);
        self.lost_at.get_or_insert_with(tokio::time::Instant::now);
        self.connection.disconnect();
        self.leave_route();
        let refuse = || Error::Text(reason.clone());
        for reply in self
            .in_flight
            .take()
            .into_iter()
            .flat_map(|active| active.replies)
        {
            drop(reply.send(Err(refuse())));
        }
        for waiting in std::mem::take(&mut self.pending) {
            waiting.reply.reject(refuse());
        }
        if let Some(sending) = self.sending.take() {
            self.sent(
                sending,
                Err(text!(
                    "The connection to the other computer was lost, so the file did not arrive. Send it again."
                )),
            )
            .await;
        }
        self.reset();
        self.capture_requested = false;
        self.confirmed_focus = false;
        self.resize_owner = None;
        drop(
            self.changes
                .send(SessionChange::RemoteInterrupted {
                    id: self.connection.session.id,
                    incarnation: self.connection.session.incarnation_id,
                    instance_id: self.instance_id,
                    reason,
                })
                .await,
        );
        None
    }

    async fn resume(&mut self, connection: RemoteConnection) {
        if connection.session.incarnation_id != self.connection.session.incarnation_id
            || self.link == Link::Open
        {
            connection.disconnect();
            return;
        }
        self.controls = connection.control_handle();
        self.connection = connection;
        self.set_link(Link::Open);
        self.lost_at = None;
        drop(self.changes.send(SessionChange::RemoteResumed).await);
    }

    fn hold(&mut self, request: Request) {
        if self.held.len() < CONTROL_CAPACITY {
            self.held.push_back(request);
        } else {
            reject(request, Error::Busy);
        }
    }

    fn forward(&self, request: Request) {
        match request {
            Request::Canvas { reply, .. } if reply.is_closed() => {}
            Request::Document { reply, .. } if reply.is_closed() => {}
            Request::Canvas { request, reply } => {
                let controls = self.controls.clone();
                self.carrying.push(tokio::spawn(async move {
                    let answer = controls
                        .send_control(TerminalControl::Canvas { request })
                        .await;
                    drop(reply.send(answer.map_err(Error::from)));
                }));
            }
            Request::Document {
                pipe,
                key,
                name,
                reply,
            } => {
                let ends = self
                    .controls
                    .open_pipe(pipe, key, name)
                    .map(|(ends, carrying)| {
                        self.carrying.push(carrying);
                        ends
                    })
                    .map_err(Error::from);
                drop(reply.send(ends));
            }
            _ => {}
        }
    }

    fn set_link(&mut self, link: Link) {
        self.link = link;
        self.shared_link.store(link as u8, Ordering::Release);
    }

    fn dormant(&self) -> bool {
        matches!(self.link, Link::Paused | Link::Waking)
    }

    fn lost_too_long(&self) -> bool {
        self.link == Link::Lost
            && self
                .lost_at
                .is_some_and(|at| at.elapsed() >= RECONNECT_WAIT)
    }

    async fn wake(&mut self) {
        self.set_link(Link::Waking);
        drop(
            self.changes
                .send(SessionChange::RemoteWanted {
                    id: self.connection.session.id,
                    incarnation: self.connection.session.incarnation_id,
                    instance_id: self.instance_id,
                })
                .await,
        );
    }

    fn idle(&self) -> bool {
        self.in_flight.is_none()
            && self.queued.is_empty()
            && self.files.is_empty()
            && self.sending.is_none()
            && self.pending.is_empty()
            && self.held.is_empty()
            && self.requests.is_empty()
            && self.carrying.is_empty()
    }

    async fn pause(&mut self) {
        self.set_link(Link::Paused);
        self.connection.disconnect();
        self.leave_route();
        self.reset();
        self.capture_requested = false;
        self.confirmed_focus = false;
        self.resize_owner = None;
        drop(
            self.changes
                .send(SessionChange::RemotePaused {
                    id: self.connection.session.id,
                    incarnation: self.connection.session.incarnation_id,
                    instance_id: self.instance_id,
                })
                .await,
        );
    }

    fn wants_capture(&self) -> bool {
        self.link == Link::Open
            && !self.capture_requested
            && self.future_checkpoint.is_none()
            && (!self.pending.is_empty() || self.subscribers.caught_up())
    }

    async fn request_capture(&mut self) -> Result<()> {
        if self.wants_capture() {
            self.controls.request_checkpoint().await?;
            self.capture_requested = true;
            self.capture_asked = tokio::time::Instant::now();
        }
        Ok(())
    }

    async fn add_capture(&mut self, reply: CaptureReply) -> Result<()> {
        if self.connection.session.dosi {
            reply.reject(Error::NotFound);
            return Ok(());
        }
        if self.pending.len() >= 32 {
            reply.reject(Error::Busy);
            return Ok(());
        }
        if let CaptureReply::Checkpoint { connection, .. } = &reply
            && !self.subscribers.contains(*connection)
        {
            reply.reject(Error::Stale);
            return Ok(());
        }
        let reply = match reply {
            CaptureReply::Subscribe(sender) if self.subscribers.is_empty() => {
                match self.initial_checkpoint.take() {
                    Some((kept, at))
                        if at.elapsed() < INITIAL_CHECKPOINT_MAX_AGE
                            && self.can_replay(kept.next_sequence) =>
                    {
                        self.subscribe_from(sender, kept.checkpoint, kept.next_sequence);
                        return Ok(());
                    }
                    _ => CaptureReply::Subscribe(sender),
                }
            }
            reply => reply,
        };
        self.pending.push(PendingCapture {
            reply,
            minimum_cut: self.next_sequence.unwrap_or(0),
            deadline: tokio::time::Instant::now() + BOOTSTRAP_TIMEOUT,
        });
        self.request_capture().await
    }

    fn geometry(&mut self, size: TerminalSize, cell: CellPixels, cut: u64) {
        if self.grid.is_some_and(|previous| previous != (size, cell)) {
            self.subscribers.control(&ControlFrame::Resize {
                rows: size.rows(),
                cols: size.cols(),
                cell,
                at_sequence: cut,
            });
            self.last_resize = Some(cut);
            if self
                .initial_checkpoint
                .as_ref()
                .is_some_and(|(kept, _)| kept.next_sequence <= cut)
            {
                self.initial_checkpoint = None;
            }
        }
        self.grid = Some((size, cell));
    }

    fn can_replay(&self, cut: u64) -> bool {
        let Some(current) = self.next_sequence else {
            return false;
        };
        cut <= current
            && (cut == current
                || (self.recent.reaches(cut)
                    && self.last_resize.is_none_or(|sequence| sequence < cut)))
    }

    fn subscribe_from(
        &mut self,
        reply: oneshot::Sender<Result<Subscription>>,
        checkpoint: Checkpoint,
        cut: u64,
    ) {
        let result =
            self.subscribers
                .subscribe(self.connection.session.incarnation_id, checkpoint, cut);
        match result {
            Ok(subscription) => {
                let id = subscription.connection_id;
                let frames = self.recent.since(cut);
                if !self.subscribers.replay(id, &frames) {
                    self.subscribers.remove(id);
                    drop(reply.send(Err(Error::Busy)));
                    return;
                }
                let lifetime = self.subscribers.authorization(id);
                if reply.send(Ok(subscription)).is_err() {
                    self.subscribers.remove(id);
                } else if let Ok(lifetime) = lifetime {
                    self.leaving.push(lifetime.cancelled_owned());
                }
            }
            Err(error) => {
                drop(reply.send(Err(error)));
            }
        }
    }

    fn fulfill(&mut self, checkpoint: Checkpoint, cut: u64) {
        let current = self.next_sequence.unwrap_or(cut);
        if cut == current {
            self.subscribers.refresh(&checkpoint, cut);
        }
        let replayable = self.can_replay(cut);
        let mut pending = Vec::new();
        for waiting in std::mem::take(&mut self.pending) {
            if waiting.reply.is_closed() {
                continue;
            }
            if cut < waiting.minimum_cut || cut > current {
                pending.push(waiting);
                continue;
            }
            match waiting.reply {
                CaptureReply::Checkpoint { connection, reply } => {
                    let result =
                        self.subscribers
                            .authorization(connection)
                            .map(|_| CheckpointCut {
                                checkpoint: checkpoint.clone(),
                                next_sequence: cut,
                            });
                    drop(reply.send(result));
                }
                CaptureReply::Subscribe(reply) => {
                    if !replayable {
                        pending.push(PendingCapture {
                            reply: CaptureReply::Subscribe(reply),
                            ..waiting
                        });
                        continue;
                    }
                    self.subscribe_from(reply, checkpoint.clone(), cut);
                }
            }
        }
        self.pending = pending;
        if self.subscribers.is_empty()
            && replayable
            && self
                .initial_checkpoint
                .as_ref()
                .is_none_or(|(kept, _)| kept.next_sequence <= cut)
        {
            self.initial_checkpoint = Some((
                CheckpointCut {
                    checkpoint,
                    next_sequence: cut,
                },
                tokio::time::Instant::now(),
            ));
        }
    }

    fn update(&mut self, update: RemoteUpdate) -> Result<()> {
        match update {
            RemoteUpdate::Raw { sequence, bytes } => {
                let expected = self.next_sequence.ok_or_else(|| {
                    Error::Other("Remote output arrived before a terminal snapshot.".to_owned())
                })?;
                if sequence != expected || bytes.len() > MAX_RAW_BYTES {
                    return Err(Error::Other(
                        "Remote output is out of order or exceeds its buffer bound.".to_owned(),
                    ));
                }
                let next = sequence.checked_add(1).ok_or_else(|| {
                    Error::Other("Terminal output sequence exhausted.".to_owned())
                })?;
                let frame = DataFrame { sequence, bytes };
                self.recent.push(frame.clone());
                if self
                    .initial_checkpoint
                    .as_ref()
                    .is_some_and(|(kept, _)| !self.recent.reaches(kept.next_sequence))
                {
                    self.initial_checkpoint = None;
                }
                self.subscribers.data(&frame);
                self.next_sequence = Some(next);
                if self
                    .future_checkpoint
                    .as_ref()
                    .is_some_and(|cut| cut.next_sequence == next)
                    && let Some(cut) = self.future_checkpoint.take()
                {
                    self.geometry(cut.checkpoint.size(), cut.checkpoint.cell(), next);
                    self.fulfill(cut.checkpoint, next);
                }
            }
            RemoteUpdate::Checkpoint {
                checkpoint,
                next_sequence: cut,
            } => {
                validate_terminal_checkpoint(&checkpoint)?;
                if let Some(metadata) = checkpoint.metadata.clone() {
                    self.metadata = Some(*metadata);
                }
                self.capture_requested = false;
                match self.next_sequence {
                    None => {
                        self.next_sequence = Some(cut);
                        if std::mem::take(&mut self.resyncing) {
                            self.subscribers.control(&ControlFrame::Snapshot {
                                checkpoint: checkpoint.clone(),
                                next_sequence: cut,
                            });
                        }
                        self.geometry(checkpoint.size(), checkpoint.cell(), cut);
                    }
                    Some(current) if cut > current => {
                        if self
                            .future_checkpoint
                            .as_ref()
                            .is_none_or(|existing| existing.next_sequence <= cut)
                        {
                            self.future_checkpoint = Some(CheckpointCut {
                                checkpoint,
                                next_sequence: cut,
                            });
                        }
                        return Ok(());
                    }
                    Some(current) if cut == current => {
                        self.geometry(checkpoint.size(), checkpoint.cell(), cut);
                    }
                    Some(_) => {}
                }
                self.fulfill(checkpoint, cut);
            }
            RemoteUpdate::Metadata(metadata) => self.metadata = Some(metadata),
            RemoteUpdate::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            } => {
                if self.next_sequence != Some(at_sequence) {
                    return Err(Error::Other(
                        "Remote resize arrived out of order.".to_owned(),
                    ));
                }
                let size = TerminalSize::new(rows, cols)
                    .map_err(|error| Error::Invalid(error.to_string()))?;
                self.geometry(size, cell, at_sequence);
            }
            RemoteUpdate::Resync => self.reset(),
            RemoteUpdate::File { sent, total } => self.file_progress(sent, total),
            RemoteUpdate::Stalled(stalled) => {
                self.stalled.store(stalled, Ordering::Release);
                self.tell_route();
            }
            RemoteUpdate::Direct(direct) => {
                self.direct.store(direct, Ordering::Release);
                self.tell_route();
            }
            RemoteUpdate::Ended(_) | RemoteUpdate::Closed { .. } => return Err(Error::Stopped),
        }
        Ok(())
    }

    fn route(&self) -> (bool, bool) {
        (
            self.stalled.load(Ordering::Acquire),
            self.direct.load(Ordering::Acquire),
        )
    }

    fn leave_route(&mut self) {
        self.stalled.store(false, Ordering::Release);
        self.direct.store(false, Ordering::Release);
        self.tell_route();
    }

    fn tell_route(&mut self) {
        let route = self.route();
        if route != self.told_route && self.changes.try_send(self.route_change()).is_ok() {
            self.told_route = route;
        }
    }

    fn queue(&mut self, queued: QueuedControl) {
        if self.queued.len() >= CONTROL_CAPACITY {
            if let Some(reply) = queued.reply {
                drop(reply.send(Err(Error::Busy)));
            }
            return;
        }
        match (queued.connection, &queued.control) {
            (Some(id), TerminalControl::Input { .. }) => {
                self.typed_at = Some(tokio::time::Instant::now());
                if !self.has_size_of(id) && !self.claims(id) {
                    self.queued.extend(self.claim(id));
                }
            }
            (Some(id), TerminalControl::Focus { focused }) => {
                let (focused, returning) = (*focused, queued.returning);
                self.queued.push_back(queued);
                self.view_focused(id, focused, returning);
                return;
            }
            (None, TerminalControl::Input { .. })
                if self.typed_at.is_some_and(|at| at.elapsed() < super::TYPING) =>
            {
                if let Some(reply) = queued.reply {
                    drop(reply.send(Err(Error::Text(super::someone_typing()))));
                }
                return;
            }
            _ => {}
        }
        self.queued.push_back(queued);
    }

    fn view_focused(&mut self, id: Uuid, focused: bool, returning: bool) {
        if !focused {
            if self.link == Link::Lost {
                self.returning.insert(id);
            }
            self.claiming.take_if(|claiming| *claiming == id);
            return;
        }
        if self.returning.remove(&id) || returning {
            return;
        }
        match self.claim(id) {
            Some(claim) => self.queued.push_back(claim),
            None => self.claiming = Some(id),
        }
    }

    fn claim(&self, id: Uuid) -> Option<QueuedControl> {
        let mut control = self.requested.get(&id)?.control.clone();
        if let TerminalControl::Resize { claim, .. } = &mut control {
            *claim = true;
        }
        Some(QueuedControl {
            connection: Some(id),
            control,
            reply: None,
            budget: None,
            returning: false,
        })
    }

    fn has_size_of(&self, id: Uuid) -> bool {
        self.requested.get(&id).and_then(RequestedResize::size)
            == self.grid.map(|(size, _)| (size.rows(), size.cols()))
    }

    fn claims(&self, id: Uuid) -> bool {
        self.queued.iter().any(|queued| {
            queued.connection == Some(id)
                && matches!(queued.control, TerminalControl::Resize { claim: true, .. })
        }) || self
            .in_flight
            .as_ref()
            .and_then(|active| active.resize_owner.as_ref())
            .is_some_and(|(owner, _)| *owner == id)
    }

    fn next_control(&mut self) {
        if self.in_flight.is_some() || self.next_sequence.is_none() {
            return;
        }
        if let Some((owner, _)) = self.resize_owner.take_if(|(_, token)| token.is_cancelled()) {
            self.give_size_back(owner);
        }
        self.focused.retain(|id| self.subscribers.contains(*id));
        self.requested
            .retain(|id, _| self.subscribers.contains(*id));
        let aggregate = !self.focused.is_empty();
        if aggregate != self.confirmed_focus {
            self.begin(
                TerminalControl::Focus { focused: aggregate },
                Vec::new(),
                None,
                Vec::new(),
                false,
            );
            return;
        }
        while let Some(queued) = self.queued.pop_front() {
            if queued
                .reply
                .as_ref()
                .is_some_and(oneshot::Sender::is_closed)
            {
                continue;
            }
            let authorization = match queued
                .connection
                .map(|id| self.subscribers.authorization(id))
                .transpose()
            {
                Ok(authorization) => authorization,
                Err(error) => {
                    if let Some(reply) = queued.reply {
                        drop(reply.send(Err(error)));
                    }
                    continue;
                }
            };
            let mut resize_owner = None;
            let mut control = queued.control;
            let (mut replies, mut budgets) = (Vec::new(), Vec::new());
            match &mut control {
                TerminalControl::Focus { focused } => {
                    let Some(id) = queued.connection else {
                        if let Some(reply) = queued.reply {
                            drop(reply.send(Err(Error::Stale)));
                        }
                        continue;
                    };
                    if *focused {
                        self.focused.insert(id);
                    } else {
                        self.focused.remove(&id);
                    }
                    *focused = !self.focused.is_empty();
                    if *focused == self.confirmed_focus {
                        if let Some(reply) = queued.reply {
                            drop(reply.send(Ok(Value::Null)));
                        }
                        continue;
                    }
                }
                TerminalControl::Resize { .. } => {
                    let id = match self.check_resize(queued.connection, &mut control) {
                        Ok(id) => id,
                        Err(error) => {
                            if let Some(reply) = queued.reply {
                                drop(reply.send(Err(error)));
                            }
                            continue;
                        }
                    };
                    resize_owner = authorization.map(|token| (id, token));
                }
                TerminalControl::Input { bytes } => {
                    self.merge_input(queued.connection, bytes, &mut replies, &mut budgets);
                }
                TerminalControl::Message { .. }
                | TerminalControl::Interrupt
                | TerminalControl::Close
                | TerminalControl::Canvas { .. }
                | TerminalControl::Agent { .. }
                | TerminalControl::Seen
                | TerminalControl::Changes => {}
            }
            if let Some(reply) = queued.reply {
                replies.insert(0, reply);
            }
            budgets.extend(queued.budget);
            let delivers =
                queued.connection.is_none() && matches!(control, TerminalControl::Input { .. });
            self.begin(control, replies, resize_owner, budgets, delivers);
            break;
        }
    }

    fn give_size_back(&mut self, owner: Uuid) {
        let current = self.grid.map(|(size, _)| (size.rows(), size.cols()));
        if current.is_none()
            || self.requested.get(&owner).and_then(RequestedResize::size) != current
        {
            return;
        }
        let Some((id, control)) = self
            .focused
            .iter()
            .filter(|id| self.subscribers.contains(**id))
            .filter_map(|id| self.requested.get(id).map(|requested| (*id, requested)))
            .max_by_key(|(_, requested)| requested.taken_turn)
            .map(|(id, requested)| (id, requested.control.clone()))
        else {
            return;
        };
        let waiting = self.queued.iter().any(|queued| {
            queued.connection == Some(id)
                && matches!(queued.control, TerminalControl::Resize { .. })
        });
        if !waiting {
            self.queued.push_back(QueuedControl {
                connection: Some(id),
                control,
                reply: None,
                budget: None,
                returning: false,
            });
        }
    }

    fn merge_input(
        &mut self,
        connection: Option<Uuid>,
        bytes: &mut Vec<u8>,
        replies: &mut Vec<oneshot::Sender<Result<Value>>>,
        budgets: &mut Vec<OwnedSemaphorePermit>,
    ) {
        while let Some(next) = self.queued.front()
            && next.connection == connection
            && let TerminalControl::Input { bytes: more } = &next.control
            && bytes.len() + more.len() <= MERGED_INPUT_BYTES
            && let Some(next) = self.queued.pop_front()
        {
            if next.reply.as_ref().is_some_and(oneshot::Sender::is_closed) {
                continue;
            }
            if let TerminalControl::Input { bytes: more } = next.control {
                bytes.extend(more);
            }
            replies.extend(next.reply);
            budgets.extend(next.budget);
        }
    }

    fn check_resize(
        &mut self,
        connection: Option<Uuid>,
        control: &mut TerminalControl,
    ) -> Result<Uuid> {
        let id = connection.ok_or(Error::Stale)?;
        let taken_turn = self
            .requested
            .get(&id)
            .map_or(0, |requested| requested.taken_turn);
        self.requested.insert(
            id,
            RequestedResize {
                control: control.clone(),
                taken_turn,
            },
        );
        let TerminalControl::Resize {
            rows,
            cols,
            width_pixels,
            height_pixels,
            cell_width_pixels,
            cell_height_pixels,
            claim,
            ..
        } = control
        else {
            return Err(Error::Invalid("Expected a terminal resize.".to_owned()));
        };
        validate_resize(
            *rows,
            *cols,
            *width_pixels,
            *height_pixels,
            *cell_width_pixels,
            *cell_height_pixels,
        )?;
        *claim = *claim || self.claiming == Some(id);
        if self
            .resize_owner
            .as_ref()
            .is_some_and(|(owner, token)| *owner != id && !token.is_cancelled())
            && !*claim
        {
            return Err(Error::Refused(text!(
                "Another terminal view controls the size. Focus this view to resize it."
            )));
        }
        self.claiming.take_if(|claiming| *claiming == id);
        Ok(id)
    }

    fn begin(
        &mut self,
        control: TerminalControl,
        replies: Vec<oneshot::Sender<Result<Value>>>,
        resize_owner: Option<(Uuid, CancellationToken)>,
        budgets: Vec<OwnedSemaphorePermit>,
        delivers: bool,
    ) {
        let focus = match &control {
            TerminalControl::Focus { focused } => Some(*focused),
            _ => None,
        };
        let input = matches!(control, TerminalControl::Input { .. });
        let controls = self.controls.clone();
        self.in_flight = Some(InFlight {
            result: Box::pin(async move { controls.send_control(control).await }),
            replies,
            input,
            delivers,
            focus,
            resize_owner,
            _budgets: budgets,
        });
    }

    fn deliver(&self, replies: Vec<oneshot::Sender<Result<Value>>>) {
        let delivered = self.controls.delivered();
        self.carrying.push(tokio::spawn(async move {
            let failure = delivered.await.err().map(|error| error.text());
            for reply in replies {
                drop(
                    reply.send(
                        failure
                            .clone()
                            .map_or(Ok(Value::Null), |text| Err(Error::Text(text))),
                    ),
                );
            }
        }));
    }

    fn finish_control(&mut self, result: crate::network::Result<Value>) -> Result<()> {
        let Some(active) = self.in_flight.take() else {
            return Err(Error::Stopped);
        };
        if active.delivers && result.is_ok() {
            self.deliver(active.replies);
            return Ok(());
        }
        let mut fatal = None;
        if result.is_ok() {
            if let Some(focus) = active.focus {
                self.confirmed_focus = focus;
            }
            if let Some(owner) = active.resize_owner {
                let taken_turn = self
                    .requested
                    .values()
                    .map(|requested| requested.taken_turn)
                    .max()
                    .map_or(1, |latest| latest + 1);
                if let Some(requested) = self.requested.get_mut(&owner.0) {
                    requested.taken_turn = taken_turn;
                }
                self.resize_owner = Some(owner);
            }
        } else if active.input
            || active.focus.is_some()
            || matches!(
                result,
                Err(crate::network::Error::Closed | crate::network::Error::Stale)
            )
        {
            fatal = result.as_ref().err().map(|error| {
                text!(
                    "The session's computer did not confirm the control ({error}), and Kodosi did not send it again.",
                    error = error.text()
                )
            });
        }
        let failure = result.as_ref().err().map(crate::network::Error::text);
        let mut replies = active.replies.into_iter();
        if let Some(first) = replies.next() {
            drop(first.send(result.map_err(Error::from)));
        }
        for reply in replies {
            drop(
                reply.send(
                    failure
                        .as_ref()
                        .map_or(Ok(Value::Null), |message| Err(Error::Text(message.clone()))),
                ),
            );
        }
        fatal.map_or(Ok(()), |reason| Err(Error::Text(reason)))
    }

    async fn maintain(&mut self) -> Result<()> {
        if let Some(metadata) = self.metadata.take()
            && let Err(mpsc::error::TrySendError::Full(SessionChange::Metadata {
                metadata, ..
            })) = self.changes.try_send(self.metadata_change(metadata))
        {
            self.metadata = Some(metadata);
        }
        self.subscribers.prune();
        self.tell_route();
        if self.lost_too_long() {
            for reply in self.queued.drain(..).filter_map(|queued| queued.reply) {
                drop(reply.send(Err(Error::Text(reconnecting()))));
            }
            for request in std::mem::take(&mut self.held) {
                reject(request, Error::Text(reconnecting()));
            }
        }
        let now = tokio::time::Instant::now();
        let mut pending = Vec::new();
        for waiting in std::mem::take(&mut self.pending) {
            if waiting.reply.is_closed() {
                continue;
            }
            if now >= waiting.deadline {
                waiting.reply.reject(Error::Other(
                    "The host did not send a current terminal snapshot.".to_owned(),
                ));
            } else {
                pending.push(waiting);
            }
        }
        self.pending = pending;
        if now >= self.capture_asked + BOOTSTRAP_TIMEOUT
            || self.pending.is_empty() && !self.subscribers.caught_up()
        {
            self.capture_requested = false;
        }
        if now < self.capture_asked + LOOK_AGAIN {
            return Ok(());
        }
        self.request_capture().await
    }

    fn due(&self) -> Option<tokio::time::Instant> {
        let lost = self
            .lost_at
            .filter(|_| {
                self.link == Link::Lost && !(self.queued.is_empty() && self.held.is_empty())
            })
            .map(|at| at + RECONNECT_WAIT);
        self.pending
            .iter()
            .map(|waiting| waiting.deadline)
            .chain(
                self.capture_requested
                    .then_some(self.capture_asked + BOOTSTRAP_TIMEOUT),
            )
            .chain(
                self.wants_capture()
                    .then_some(self.capture_asked + LOOK_AGAIN),
            )
            .chain(lost)
            .min()
    }

    fn awaits_reading(&self) -> bool {
        self.link == Link::Open
            && !self.capture_requested
            && self.future_checkpoint.is_none()
            && self.subscribers.reading_behind()
    }

    fn unsent(&self) -> bool {
        (self.metadata.is_some() || self.route() != self.told_route) && !self.changes.is_closed()
    }

    fn tell_unsent(&mut self, room: mpsc::OwnedPermit<SessionChange>) {
        if let Some(metadata) = self.metadata.take() {
            drop(room.send(self.metadata_change(metadata)));
        } else if self.route() != self.told_route {
            self.told_route = self.route();
            drop(room.send(self.route_change()));
        }
    }

    fn metadata_change(&self, metadata: super::TerminalMetadata) -> SessionChange {
        SessionChange::Metadata {
            id: self.connection.session.id,
            incarnation: self.connection.session.incarnation_id,
            instance_id: self.instance_id,
            metadata,
        }
    }

    fn route_change(&self) -> SessionChange {
        SessionChange::RemoteRoute {
            id: self.connection.session.id,
            incarnation: self.connection.session.incarnation_id,
            instance_id: self.instance_id,
        }
    }

    fn connection_update(&mut self, update: Option<RemoteUpdate>) -> Step {
        if matches!(
            &update,
            None | Some(RemoteUpdate::Closed { .. } | RemoteUpdate::Ended(_))
        ) && let Some(result) = self
            .in_flight
            .as_mut()
            .and_then(|active| active.result.as_mut().now_or_never())
            && let Err(error) = self.finish_control(result)
        {
            return Step::Failed(error.text());
        }
        match update {
            Some(RemoteUpdate::Ended(end)) => Step::Ended(end),
            Some(RemoteUpdate::Closed { reason }) => Step::Failed(reason),
            Some(update) => Step::from(self.update(update)),
            None => Step::Failed(text!("The remote host disconnected.")),
        }
    }

    fn file_progress(&self, sent: u64, total: u64) {
        if let Some(sending) = self
            .sending
            .as_ref()
            .filter(|sending| sending.total == total)
        {
            drop(self.changes.try_send(SessionChange::File {
                id: self.connection.session.id,
                incarnation: self.connection.session.incarnation_id,
                instance_id: self.instance_id,
                name: sending.file.shown.clone(),
                state: FileState::Sending,
                sent,
                total,
                message: None,
            }));
        }
    }

    fn wait_files(&mut self, files: Vec<Outgoing>) -> Result<()> {
        let files = files
            .into_iter()
            .filter(|outgoing| {
                outgoing.to != FileUse::Paste
                    || !self
                        .sending
                        .iter()
                        .map(|sending| &sending.file)
                        .chain(&self.files)
                        .any(|going| going.is(&outgoing.file, outgoing.to))
            })
            .collect::<Vec<_>>();
        if self.files.len() + files.len() > FILES_WAITING {
            return Err(Error::Refused(text!(
                "Kodosi still sends earlier files to this session. Send this in a moment."
            )));
        }
        self.files.extend(files);
        Ok(())
    }

    async fn next_file(&mut self) {
        let open = self.connection.session.dosi || self.next_sequence.is_some();
        if self.sending.is_some() || !open {
            return;
        }
        let Some(file) = self.files.pop_front() else {
            return;
        };
        let total = file.file.bytes.len() as u64;
        let result = Box::pin(
            self.controls
                .send_file(file.file.clone(), file.to, file.following),
        );
        self.tell_file(file.shown.clone(), FileState::Sending, 0, total, None)
            .await;
        self.sending = Some(Sending {
            file,
            total,
            result,
        });
    }

    async fn sent(&mut self, sending: Sending, result: std::result::Result<Option<String>, Text>) {
        let Sending { file, total, .. } = sending;
        let (state, sent, message) = match &result {
            Ok(_) => (FileState::Sent, total, None),
            Err(message) => (FileState::Failed, 0, Some(message.clone())),
        };
        self.tell_file(file.shown, state, sent, total, message)
            .await;
        if let Some(done) = file.done {
            drop(done.send(match result {
                Ok(Some(key)) => Ok(key),
                Ok(None) => Err(Error::Text(text!("The canvas did not take the file."))),
                Err(message) => Err(Error::Text(message)),
            }));
        }
    }

    async fn tell_file(
        &mut self,
        name: Option<String>,
        state: FileState,
        sent: u64,
        total: u64,
        message: Option<Text>,
    ) {
        drop(
            self.changes
                .send(SessionChange::File {
                    id: self.connection.session.id,
                    incarnation: self.connection.session.incarnation_id,
                    instance_id: self.instance_id,
                    name,
                    state,
                    sent,
                    total,
                    message,
                })
                .await,
        );
    }

    async fn step(&mut self, mut timer: Pin<&mut tokio::time::Sleep>) -> Step {
        let interrupted = self.link != Link::Open;
        if !interrupted && *self.hidden.borrow() && self.idle() {
            self.pause().await;
            return Step::Next;
        }
        if !interrupted {
            for request in std::mem::take(&mut self.held) {
                self.forward(request);
            }
            self.next_control();
            self.next_file().await;
        }
        let (reading, unsent) = (self.awaits_reading(), self.unsent());
        let due = self.due();
        if let Some(at) = due
            && timer.deadline() != at
        {
            timer.as_mut().reset(at);
        }
        let outcome = tokio::select! {
            () = self.cancellation.cancelled() => return Step::Stop(text!("Disconnected from the session.")),
            result = async { match self.in_flight.as_mut() { Some(active) => active.result.as_mut().await, None => std::future::pending().await } } => self.finish_control(result),
            result = async { match self.sending.as_mut() { Some(sending) => sending.result.as_mut().await, None => std::future::pending().await } } => {
                if let Some(sending) = self.sending.take() {
                    self.sent(sending, result.map_err(|error| error.text())).await;
                }
                Ok(())
            }
            update = self.connection.updates.recv(), if !interrupted => match self.connection_update(update) {
                Step::Next => Ok(()),
                step => return step,
            },
            request = self.requests.recv() => {
                if request.as_ref().is_some_and(wakes) && self.dormant() {
                    self.wake().await;
                }
                match request {
                Some(Request::Reconnected(connection)) => { self.resume(*connection).await; Ok(()) }
                Some(Request::Subscribe(reply)) => self.add_capture(CaptureReply::Subscribe(reply)).await,
                Some(Request::Checkpoint { connection, reply }) => self.add_capture(CaptureReply::Checkpoint { connection, reply }).await,
                Some(Request::Unsubscribe(id)) => { self.subscribers.remove(id); self.focused.remove(&id); self.claiming.take_if(|claiming| *claiming == id); self.returning.remove(&id); Ok(()) }
                Some(Request::Control(queued)) if self.lost_too_long() => {
                    if let Some(reply) = queued.reply {
                        drop(reply.send(Err(Error::Text(reconnecting()))));
                    }
                    Ok(())
                }
                Some(Request::Control(queued)) => {
                    self.queue(queued);
                    Ok(())
                }
                Some(request @ (Request::Canvas { .. } | Request::Document { .. })) if self.lost_too_long() => {
                    reject(request, Error::Text(reconnecting()));
                    Ok(())
                }
                Some(request @ (Request::Canvas { .. } | Request::Document { .. })) if interrupted => {
                    self.hold(request);
                    Ok(())
                }
                Some(request @ (Request::Canvas { .. } | Request::Document { .. })) => {
                    self.forward(request);
                    Ok(())
                }
                Some(Request::Files { files, reply }) => {
                    drop(reply.send(self.wait_files(files)));
                    Ok(())
                }
                None => return Step::Stop(text!("Disconnected from the session.")),
                }
            }
            Some(()) = self.leaving.next() => Ok(()),
            Some(_) = self.carrying.next() => Ok(()),
            Ok(()) = self.hidden.changed() => Ok(()),
            () = std::future::poll_fn(|context| abandoned(&mut self.pending, context)), if !self.pending.is_empty() => Ok(()),
            () = self.subscribers.read_up(), if reading => Ok(()),
            room = async { self.changes.clone().reserve_owned().await }, if unsent => {
                if let Ok(room) = room {
                    self.tell_unsent(room);
                }
                Ok(())
            }
            () = timer, if due.is_some() => Ok(()),
        };
        if let Err(error) = outcome {
            return Step::Failed(error.text());
        }
        Step::from(self.maintain().await)
    }

    async fn run(mut self) {
        let timer = tokio::time::sleep_until(tokio::time::Instant::now());
        tokio::pin!(timer);
        let mut ended = None;
        let reason = loop {
            if self.cancellation.is_cancelled() {
                break text!("Disconnected from the session.");
            }
            match self.step(timer.as_mut()).await {
                Step::Next => {}
                Step::Failed(failure) => {
                    if let Some(reason) = self.interrupt(failure).await {
                        break reason;
                    }
                }
                Step::Stop(reason) => break reason,
                Step::Ended(end) => {
                    ended = Some(end.final_sequence);
                    break end.reason;
                }
            }
            if self.link == Link::Lost && self.subscribers.is_empty() {
                break text!("Disconnected from the session.");
            }
        };
        self.cancellation.cancel();
        self.connection.disconnect();
        self.requests.close();
        self.subscribers.close(
            &reason,
            ended.or(self.next_sequence).unwrap_or(self.delivered),
        );
        if let Some(sending) = self.sending.take() {
            self.sent(sending, Err(reason.clone())).await;
        }
        for waiting in std::mem::take(&mut self.files) {
            if let Some(done) = waiting.done {
                drop(done.send(Err(Error::Text(reason.clone()))));
            } else {
                let total = waiting.file.bytes.len() as u64;
                self.tell_file(
                    waiting.shown,
                    FileState::Failed,
                    0,
                    total,
                    Some(reason.clone()),
                )
                .await;
            }
        }
        for waiting in self.pending {
            waiting.reply.reject(Error::Text(reason.clone()));
        }
        for queued in self.queued {
            if let Some(reply) = queued.reply {
                drop(reply.send(Err(Error::Text(reason.clone()))));
            }
        }
        for reply in self.in_flight.into_iter().flat_map(|active| active.replies) {
            drop(reply.send(Err(Error::Text(reason.clone()))));
        }
        for request in self.held {
            reject(request, Error::Text(reason.clone()));
        }
        if ended.is_some() {
            drop(
                self.changes
                    .send(SessionChange::RemoteEnded {
                        id: self.connection.session.id,
                        instance_id: self.instance_id,
                    })
                    .await,
            );
        }
        drop(
            self.changes
                .send(SessionChange::RemoteClosed {
                    id: self.connection.session.id,
                    incarnation: self.connection.session.incarnation_id,
                    instance_id: self.instance_id,
                    reason,
                })
                .await,
        );
    }
}

fn validate_resize(
    rows: u16,
    cols: u16,
    width: u32,
    height: u32,
    cell_width: u32,
    cell_height: u32,
) -> Result<()> {
    let size = TerminalSize::new(rows, cols).map_err(|error| Error::Invalid(error.to_string()))?;
    if [width, height, cell_width, cell_height] == [0; 4] {
        return Ok(());
    }
    let geometry = TerminalPixelGeometry::new(width, height, cell_width, cell_height)
        .and_then(|geometry| geometry.validate_for_size(size))
        .map_err(|error| Error::Invalid(error.to_string()))?;
    u16::try_from(geometry.width_pixels())
        .map_err(|_| Error::Invalid("terminal pixel width exceeds the PTY limit".to_owned()))?;
    u16::try_from(geometry.height_pixels())
        .map_err(|_| Error::Invalid("terminal pixel height exceeds the PTY limit".to_owned()))?;
    Ok(())
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
