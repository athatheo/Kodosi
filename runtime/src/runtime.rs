#[cfg(feature = "host")]
use std::collections::HashSet;
#[cfg(feature = "host")]
use std::path::Path;
use std::path::PathBuf;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    pin::Pin,
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use futures_util::{FutureExt as _, StreamExt as _, stream::FuturesUnordered};
use serde_json::{Value, json};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot, watch},
    task::JoinSet,
};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};
use uuid::Uuid;

use crate::{
    Command, CommandEnvelope, Config, Error, Event, Result,
    network::{
        BackendClient, BackendConfig, BackendEvent, BackendReply, RemoteConnection, RemoteSession,
        TerminalControl, TerminalStatus,
    },
    protocol::{ConnectionState, SessionEntry, SessionKind, SessionStatus},
    terminal::{
        RemoteTerminal, SessionChange, Subscription, TERMINAL_INPUT_MAX_BYTES,
        TerminalPixelGeometry, TerminalSize,
    },
};
#[cfg(feature = "host")]
use crate::{chat::relay, network::LocalPublication, terminal::TerminalSession};

mod attention;
#[cfg(feature = "host")]
mod branch;
mod catalog;
#[cfg(feature = "host")]
mod changes;
mod commands;
mod dosi;
#[cfg(feature = "host")]
mod dosi_canvas;
mod faces;
#[cfg(feature = "host")]
mod look;
#[cfg(feature = "host")]
mod meeting;
#[cfg(feature = "host")]
mod messages;
mod notes;
mod order;
mod pictures;
mod pipes;
#[cfg(feature = "host")]
mod power;
mod project_seen;
#[cfg(feature = "host")]
mod restart;
#[cfg(feature = "host")]
mod restore;
pub(crate) mod saver;
mod session_details;
mod sharing;
mod speech;
#[cfg(feature = "talk")]
mod talk;
mod unread;
mod wake;

#[cfg(test)]
mod tests;

pub(crate) use sharing::Origin;

type DosiMessage = crate::dosi::Message;

#[cfg(feature = "host")]
pub(crate) fn not_published() -> crate::text::Text {
    text!("Remote access is still connecting. Try again when this device is online and approved.")
}
pub(crate) fn hosted_elsewhere() -> crate::text::Text {
    text!("Only the computer that hosts this session can change it.")
}
#[cfg(feature = "host")]
pub(crate) fn sharing_changed() -> crate::text::Text {
    text!("The sharing of this session changed. Open sharing again before you save.")
}
const MAX_SESSIONS: usize = 64;
const MAX_JOBS: usize = 64;
const MAX_TYPING: usize = 32;
#[cfg(feature = "host")]
const MAX_PUBLICATIONS_IN_FLIGHT: usize = 8;
const COMMAND_CAPACITY: usize = 128;
const MAX_QUEUED_INPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_ANSWERS: usize = 256;
#[cfg(feature = "host")]
const CALL_ANSWER: Duration = Duration::from_secs(20);
#[cfg(feature = "host")]
const HOLD: Duration = Duration::from_secs(15);
#[cfg(feature = "host")]
const AGENT_ANSWER: Duration = Duration::from_secs(2);
const ENTER_PAUSE: Duration = Duration::from_millis(500);
const STARTING: Duration = Duration::from_secs(20);
const RECONNECT_PACE: Duration = Duration::from_millis(100);
// Android cuts an app's network access five seconds after the app moves to the background.
const BACKGROUND_GRACE: Duration = Duration::from_secs(3);
const DIRECT_QUEUE: usize = 256;

type Observation = (Vec<Event>, broadcast::Receiver<Event>);

#[derive(Clone)]
pub struct RuntimeHandle {
    commands: mpsc::Sender<Request>,
    events: broadcast::Sender<Event>,
    stopped: watch::Receiver<bool>,
    clients: watch::Receiver<usize>,
    input_budget: Arc<Semaphore>,
    consumer: Arc<Consumer>,
    #[cfg(feature = "host")]
    details: watch::Receiver<u64>,
    #[cfg(feature = "host")]
    dosi_live: watch::Receiver<u64>,
    #[cfg(feature = "talk")]
    talk: Arc<TalkLine>,
}

#[cfg(feature = "talk")]
pub use talk::{Input as TalkInput, Line as TalkLine};

struct Consumer {
    id: Uuid,
    lifetime: CancellationToken,
    origin: Origin,
}

impl Consumer {
    fn new(origin: Origin) -> Self {
        Self {
            id: Uuid::now_v7(),
            lifetime: CancellationToken::new(),
            origin,
        }
    }
}

impl Drop for Consumer {
    fn drop(&mut self) {
        self.lifetime.cancel();
    }
}

enum Request {
    Command {
        envelope: CommandEnvelope,
        consumer: Uuid,
        lifetime: CancellationToken,
        origin: Origin,
    },
    TerminalCommand {
        envelope: CommandEnvelope,
        connection: Uuid,
        reply: oneshot::Sender<Result<()>>,
    },
    Snapshot(oneshot::Sender<Result<Vec<Event>>>),
    Observe {
        consumer: Uuid,
        reply: oneshot::Sender<Result<Observation>>,
    },
    #[cfg(feature = "host")]
    Scope {
        reply: oneshot::Sender<(Option<String>, u64, broadcast::Receiver<Event>)>,
    },
    Direct {
        consumer: Uuid,
        lifetime: CancellationToken,
        origin: Origin,
        reply: oneshot::Sender<mpsc::Receiver<Event>>,
    },
    Subscribe {
        session: Uuid,
        reply: oneshot::Sender<Result<Subscription>>,
    },
    Checkpoint {
        session: Uuid,
        connection: Uuid,
        reply: oneshot::Sender<Result<crate::network::CheckpointCut>>,
    },
    Unsubscribe {
        session: Uuid,
        connection: Uuid,
    },
    WatchVideo {
        pipe: Uuid,
        reply: oneshot::Sender<Result<crate::video::VideoWatch>>,
    },
    Input {
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        bytes: Bytes,
        permit: OwnedSemaphorePermit,
        reply: Option<oneshot::Sender<Result<()>>>,
    },
    Resize {
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        size: TerminalSize,
        reply: oneshot::Sender<Result<()>>,
    },
    Shutdown {
        update: bool,
    },
    #[cfg(feature = "talk")]
    Talk(TalkInput),
}

impl RuntimeHandle {
    #[cfg(feature = "talk")]
    pub const fn talk_line(&self) -> &Arc<TalkLine> {
        &self.talk
    }

    #[cfg(feature = "talk")]
    pub fn talk(&self, input: TalkInput) -> Result<()> {
        self.send(Request::Talk(input))
    }

    pub fn try_send(&self, command: CommandEnvelope) -> Result<()> {
        command.command.validate()?;
        if matches!(
            command.command,
            Command::Resize { .. } | Command::Focus { .. } | Command::Blur { .. }
        ) {
            return Err(Error::Invalid(
                "terminal control requires a current subscription".to_owned(),
            ));
        }
        self.send(Request::Command {
            envelope: command,
            consumer: self.consumer.id,
            lifetime: self.consumer.lifetime.clone(),
            origin: self.consumer.origin,
        })
    }

    #[cfg(feature = "host")]
    pub(crate) fn command_client(&self, origin: Origin) -> Self {
        Self {
            consumer: Arc::new(Consumer::new(origin)),
            ..self.clone()
        }
    }

    #[cfg(feature = "host")]
    fn answering(self) -> crate::network::Answering {
        Arc::new(move |request| {
            let handle = self.clone();
            Box::pin(async move { handle.answer_call(request).await })
        })
    }

    #[cfg(feature = "host")]
    async fn answer_call(&self, mut request: Value) -> Value {
        let held = match request["type"].as_str() {
            Some("session.details") => Some(self.details.clone()),
            Some("dosi.live") => Some(self.dosi_live.clone()),
            _ => None,
        };
        if let Some(mut version) = held
            && let Some(after) = request["after"].as_u64()
            && after == *version.borrow_and_update()
        {
            let _changed = tokio::time::timeout(HOLD, version.changed()).await;
        }
        let asked = request["requestId"].take();
        let operation = request["type"].as_str().unwrap_or_default().to_owned();
        let own = Uuid::now_v7().to_string();
        request["requestId"] = json!(own);
        let mut answer = match self.call_command(request, &own).await {
            Ok(answer) => answer,
            Err(error) => {
                let area = operation.split('.').next().unwrap_or_default();
                json!({"type":format!("{area}.error"),"operation":operation,"message":error.text()})
            }
        };
        answer["requestId"] = asked;
        answer
    }

    #[cfg(feature = "host")]
    async fn call_command(&self, request: Value, own: &str) -> Result<Value> {
        let command: Command = serde_json::from_value(request)
            .map_err(|_| Error::Text(crate::protocol::other_version()))?;
        command.validate()?;
        if !command.runs_on_other_computers() {
            return Err(Error::Refused(text!(
                "Your other devices cannot do this on this computer."
            )));
        }
        let (account_user_id, account_epoch, mut receiver) = self.subscribe_scope().await?;
        self.try_send(CommandEnvelope {
            account_user_id,
            account_epoch,
            computer: None,
            command,
        })?;
        tokio::time::timeout(CALL_ANSWER, async {
            loop {
                match receiver.recv().await {
                    Ok(event)
                        if event.recipient == Some(self.consumer.id)
                            && event.event.request_id() == Some(own)
                            && event.event.is_answer() =>
                    {
                        return Ok(serde_json::to_value(&event.event)?);
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return Err(Error::Stopped),
                }
            }
        })
        .await
        .map_err(|_| Error::Text(text!("This computer did not finish in time.")))?
    }

    pub async fn terminal_control(
        &self,
        envelope: CommandEnvelope,
        connection: Uuid,
    ) -> Result<Option<Value>> {
        if !matches!(
            envelope.command,
            Command::Resize { .. } | Command::Focus { .. } | Command::Blur { .. }
        ) || connection.is_nil()
        {
            return Err(Error::Invalid(
                "expected a subscribed terminal control".to_owned(),
            ));
        }
        let command = envelope.command.clone();
        let result = async {
            envelope.command.validate()?;
            let (reply, response) = oneshot::channel();
            self.send(Request::TerminalCommand {
                envelope,
                connection,
                reply,
            })?;
            response.await.map_err(|_| Error::Stopped)?
        }
        .await;
        Ok(crate::protocol::control_answer(&command, result))
    }

    pub fn consumer(&self) -> Uuid {
        self.consumer.id
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn local_clients(&self) -> watch::Receiver<usize> {
        self.clients.clone()
    }

    pub async fn observe(&self) -> Result<Observation> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(Request::Observe {
                consumer: self.consumer.id,
                reply,
            })
            .await
            .map_err(|_| Error::Stopped)?;
        response.await.map_err(|_| Error::Stopped)?
    }

    #[cfg(feature = "host")]
    async fn subscribe_scope(&self) -> Result<(Option<String>, u64, broadcast::Receiver<Event>)> {
        let (reply, response) = oneshot::channel();
        self.send(Request::Scope { reply })?;
        response.await.map_err(|_| Error::Stopped)
    }

    pub async fn direct(&self) -> Result<mpsc::Receiver<Event>> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(Request::Direct {
                consumer: self.consumer.id,
                lifetime: self.consumer.lifetime.clone(),
                origin: self.consumer.origin,
                reply,
            })
            .await
            .map_err(|_| Error::Stopped)?;
        response.await.map_err(|_| Error::Stopped)
    }

    pub async fn snapshot(&self) -> Result<Vec<Event>> {
        let (reply, response) = oneshot::channel();
        self.send(Request::Snapshot(reply))?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub async fn subscribe_terminal(&self, session_id: Uuid) -> Result<Subscription> {
        let (reply, response) = oneshot::channel();
        self.send(Request::Subscribe {
            session: session_id,
            reply,
        })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub async fn watch_video(&self, pipe: Uuid) -> Result<crate::video::VideoWatch> {
        let (reply, response) = oneshot::channel();
        self.send(Request::WatchVideo { pipe, reply })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub fn input(
        &self,
        session_id: Uuid,
        incarnation_id: Uuid,
        connection_id: Uuid,
        bytes: Bytes,
    ) -> Result<()> {
        let permit = self.input_permit(&bytes)?;
        self.send(Request::Input {
            session: session_id,
            incarnation: incarnation_id,
            connection: connection_id,
            bytes,
            permit,
            reply: None,
        })
    }

    pub async fn write_input(
        &self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        bytes: Bytes,
    ) -> Result<()> {
        let permit = self.input_permit(&bytes)?;
        let (reply, response) = oneshot::channel();
        self.send(Request::Input {
            session,
            incarnation,
            connection,
            bytes,
            permit,
            reply: Some(reply),
        })?;
        tokio::time::timeout(
            crate::network::CONTROL_TIMEOUT + Duration::from_secs(1),
            response,
        )
        .await
        .map_err(|_| {
            Error::Other("Input delivery was not confirmed; do not retry automatically.".into())
        })?
        .map_err(|_| Error::Stopped)?
    }

    pub async fn terminal_checkpoint(
        &self,
        session: Uuid,
        connection: Uuid,
    ) -> Result<crate::network::CheckpointCut> {
        let (reply, response) = oneshot::channel();
        self.send(Request::Checkpoint {
            session,
            connection,
            reply,
        })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub async fn unsubscribe_terminal(&self, session_id: Uuid, connection_id: Uuid) {
        drop(
            self.commands
                .send(Request::Unsubscribe {
                    session: session_id,
                    connection: connection_id,
                })
                .await,
        );
    }

    pub async fn resize(
        &self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        cols: u16,
        rows: u16,
    ) -> Result<()> {
        let size =
            TerminalSize::new(rows, cols).map_err(|error| Error::Invalid(error.to_string()))?;
        let (reply, response) = oneshot::channel();
        self.send(Request::Resize {
            session,
            incarnation,
            connection,
            size,
            reply,
        })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub async fn stopped(&self) {
        let mut stopped = self.stopped.clone();
        drop(stopped.wait_for(|stopped| *stopped).await);
    }

    pub async fn shutdown(&self) {
        self.stop(false).await;
    }

    pub async fn shutdown_for_update(&self) {
        self.stop(true).await;
    }

    async fn stop(&self, update: bool) {
        let mut stopped = self.stopped.clone();
        if *stopped.borrow() {
            return;
        }
        drop(self.commands.send(Request::Shutdown { update }).await);
        drop(stopped.wait_for(|stopped| *stopped).await);
    }

    fn input_permit(&self, bytes: &Bytes) -> Result<OwnedSemaphorePermit> {
        if bytes.len() > TERMINAL_INPUT_MAX_BYTES {
            return Err(Error::Invalid("terminal input exceeds 1 MiB".to_owned()));
        }
        let permits = u32::try_from(bytes.len()).map_err(|_| Error::Busy)?;
        Arc::clone(&self.input_budget)
            .try_acquire_many_owned(permits)
            .map_err(|_| Error::Busy)
    }

    fn send(&self, request: Request) -> Result<()> {
        if *self.stopped.borrow() {
            return Err(Error::Stopped);
        }
        self.commands
            .try_send(request)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Stopped,
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    user: Option<String>,
    epoch: u64,
    network_generation: u64,
}

#[cfg(feature = "host")]
struct Local {
    terminal: TerminalSession,
    entry: SessionEntry,
    creation: Command,
    published: bool,
    project_sequence: u64,
    worktree: Option<crate::worktree::Worktree>,
    wanted: Option<restore::Sharing>,
    conversation: restore::Conversation,
    changed: crate::agents::AgentSettings,
    runs: Option<crate::terminal::AgentRuns>,
    account_folder: Option<PathBuf>,
    marked: watch::Sender<Option<crate::terminal::Waiting>>,
    counted: Option<tokio::time::Instant>,
    counting: bool,
    files: (Uuid, PathBuf),
}

#[cfg(feature = "host")]
impl Local {
    fn stop(&self, comes_back: bool) -> impl Future<Output = ()> + use<> {
        let terminal = self.terminal.clone();
        let canvas = terminal.canvas.end(!comes_back);
        let worktree = self.worktree.clone().filter(|_| !comes_back);
        let files = (!comes_back).then(|| self.files.1.clone());
        async move {
            if terminal.close().await.is_err() {
                terminal.cancel();
            }
            canvas.await;
            if let Some(worktree) = worktree {
                crate::worktree::remove_unchanged(worktree).await;
            }
            if let Some(files) = files {
                remove_session_files(files).await;
            }
        }
    }

    fn comes_back(&self) -> bool {
        !self.terminal.is_closed() && self.entry.status != SessionStatus::Closing
    }

    fn ran(
        &self,
        agent: crate::agents::Agent,
        settings: crate::agents::AgentSettings,
    ) -> crate::agents::AgentSettings {
        match self.runs.as_ref().filter(|runs| runs.agent == agent) {
            Some(runs) => settings.ran(&runs.settings),
            None => settings,
        }
    }

    fn take_runs(&mut self) -> bool {
        let Some(agent) = self
            .entry
            .program
            .as_deref()
            .and_then(crate::agents::Agent::named)
        else {
            return false;
        };
        let settings = self.ran(
            agent,
            self.entry.program_settings.clone().unwrap_or_default(),
        );
        if self.entry.program_settings.as_ref() == Some(&settings) {
            return false;
        }
        self.entry.program_settings = Some(settings.clone());
        drop(self.terminal.set_settings(None, settings));
        true
    }

    fn set_project(
        &mut self,
        id: Uuid,
        project: Option<String>,
        mentions: &mut messages::Mentions,
    ) {
        if self.entry.project_id != project {
            mentions.forget(id);
            self.entry.project_id = project;
            self.entry.project_name = None;
        }
    }

    /// The shared browser uses the owner's own sign-ins only while nobody else sees the session.
    fn tell_canvas_who_shares(&self) {
        let shared = !self.entry.shared_with.is_empty() || self.entry.project_id.is_some();
        self.terminal.canvas.set_shared(shared);
    }

    fn publication(
        &self,
        id: Uuid,
    ) -> (
        LocalPublication,
        mpsc::Sender<crate::network::HostRequest>,
        broadcast::Receiver<crate::network::PublishedFrame>,
        crate::network::PublishedMark,
    ) {
        (
            LocalPublication {
                session_id: id,
                incarnation_id: self.terminal.incarnation_id,
                name: self.entry.name.clone(),
                project_id: self
                    .entry
                    .project_id
                    .as_deref()
                    .and_then(|id| Uuid::parse_str(id).ok()),
                project_sequence: self.project_sequence,
                shared_with: if self.entry.project_id.is_some() {
                    BTreeSet::new()
                } else {
                    self.entry.shared_with.iter().cloned().collect()
                },
                restored_from: self
                    .entry
                    .restored_from
                    .as_deref()
                    .and_then(|id| Uuid::parse_str(id).ok()),
                dosi: false,
            },
            self.terminal.host_requests.clone(),
            self.terminal.output(),
            self.marked.subscribe(),
        )
    }
}

#[cfg(feature = "host")]
struct StartedSession {
    terminal: Option<TerminalSession>,
    opens_chat: bool,
    directory: PathBuf,
    repository_dir: Option<PathBuf>,
    worktree: Option<crate::worktree::Worktree>,
}

#[cfg(feature = "host")]
impl Drop for StartedSession {
    fn drop(&mut self) {
        if let Some(terminal) = &self.terminal {
            terminal.cancel();
        }
        if let Some(worktree) = self.worktree.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(crate::worktree::remove_unchanged(worktree));
        }
    }
}

struct Opening {
    attempt: Uuid,
    cancellation: CancellationToken,
    commands: Vec<Command>,
}

struct Answer {
    consumer: Uuid,
    lifetime: CancellationToken,
    #[cfg(feature = "host")]
    recorder: Option<Uuid>,
}

#[cfg(feature = "talk")]
async fn talk_message(talks: &mut talk::Talks) -> crate::talk::Message {
    talks.message().await
}

#[cfg(not(feature = "talk"))]
async fn talk_message() {
    std::future::pending::<()>().await;
}

fn answer(command: &Command, outcome: std::result::Result<(), &Error>) -> Value {
    let operation = command.operation();
    let area = operation.split('.').next().unwrap_or(operation);
    let mut value = match outcome {
        Ok(()) => {
            json!({"type":format!("{area}.result"), "requestId":command.request_id(), "operation":operation})
        }
        Err(error) => {
            let mut value = json!({"type":format!("{area}.error"), "requestId":command.request_id(), "operation":operation, "message":error.text()});
            if matches!(error, Error::NotAllowed(_)) {
                value["refused"] = json!(true);
            }
            value
        }
    };
    if let Some(session) = command.session_id() {
        value["sessionId"] = json!(session);
    }
    match command {
        Command::ActInProject { project_id, .. }
        | Command::RenameProject { project_id, .. }
        | Command::DeleteProject { project_id, .. }
        | Command::OpenProject { project_id, .. }
        | Command::MarkProject { project_id, .. }
        | Command::InviteProject { project_id, .. }
        | Command::RemoveProjectMember { project_id, .. }
        | Command::LeaveProject { project_id, .. } => value["projectId"] = json!(project_id),
        _ => {}
    }
    value
}

fn unsent(error: Error) -> Error {
    match error {
        Error::Stopped | Error::NotFound => error,
        error => Error::Unsent(error.text()),
    }
}

struct Job {
    scope: Scope,
    completion: Completion,
}

enum Completion {
    Speech {
        request: Option<String>,
        result: Result<(u64, crate::speech::Settings)>,
    },
    #[cfg(feature = "host")]
    MeetingNotes {
        app: Uuid,
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    Input {
        result: Result<()>,
    },
    Typed {
        session: Uuid,
        number: u64,
        reply: Option<oneshot::Sender<Result<()>>>,
        result: Result<()>,
    },
    Initialized(Result<()>),
    #[cfg(feature = "host")]
    Created {
        id: Uuid,
        result: Result<StartedSession>,
    },
    #[cfg(feature = "host")]
    Account {
        id: Uuid,
        group: Option<u32>,
        account: Option<u8>,
        folder: Option<PathBuf>,
        agent: crate::agents::Agent,
        outside: bool,
        note: Option<crate::text::Text>,
        settings: crate::agents::AgentSettings,
    },
    #[cfg(feature = "host")]
    Conversation {
        id: Uuid,
        program: String,
        line: Option<restore::AgentLine>,
    },
    BackendClient {
        command: Command,
        requested: bool,
        generation: u64,
        result: Result<BackendReply>,
    },
    Connected {
        id: Uuid,
        attempt: Uuid,
        result: Result<RemoteConnection>,
    },
    #[cfg(feature = "host")]
    Published {
        id: Uuid,
        incarnation: Uuid,
        refused: bool,
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    Told {
        id: Uuid,
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    WentOn {
        id: Uuid,
        token: CancellationToken,
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    Counted {
        id: Uuid,
        changes: Result<Option<crate::worktree::WorktreeChanges>>,
    },
    #[cfg(feature = "host")]
    ChangesShown {
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    AgentTyped {
        id: Uuid,
        line: (String, crate::agents::AgentSettings),
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    AgentChangeDue,
    #[cfg(feature = "host")]
    Mentioned {
        id: Uuid,
        answers: messages::Answers,
    },
    Unpublished {
        id: Uuid,
        result: Result<()>,
    },
    TakenBack {
        marked: crate::network::Marked,
        result: Result<()>,
    },
    Seen {
        id: Uuid,
        result: Result<()>,
    },
    Terminal {
        command: Command,
        result: Result<()>,
    },
    BackgroundDue {
        command: Command,
        pausing: CancellationToken,
    },
    Paused {
        command: Command,
    },
    Read {
        command: Command,
        result: Result<String>,
    },
    ChatMessage {
        command: Command,
        pipe: Uuid,
        frame: Result<Vec<u8>>,
    },
    ChatPicture {
        commands: Vec<Command>,
        file: Result<PathBuf>,
    },
    Canvas {
        command: Command,
        result: std::result::Result<crate::canvas::CanvasAnswer, crate::text::Text>,
    },
    NoteArtwork {
        notebook: u64,
        request: ::notes::ArtworkRequest,
        data: Option<String>,
    },
    #[cfg(feature = "host")]
    Settings {
        command: Command,
        result: std::result::Result<Value, crate::text::Text>,
    },
    Document {
        pipe: Uuid,
        attempt: Uuid,
        result: Result<crate::canvas::PipeEnds>,
    },
    #[cfg(feature = "host")]
    Provider {
        command: Command,
        result: Result<Value>,
    },
    #[cfg(feature = "host")]
    Folders {
        command: Command,
        result: Result<crate::protocol::FolderList>,
    },
    #[cfg(feature = "host")]
    Repositories {
        command: Command,
        result: Result<crate::protocol::RepositoryList>,
    },
    #[cfg(feature = "host")]
    SleepChecked {
        command: Command,
        result: std::io::Result<()>,
    },
    #[cfg(feature = "host")]
    Slept {
        result: std::io::Result<()>,
        slept: bool,
    },
    Asked {
        command: Command,
        computer: String,
        result: Result<Value>,
    },
    Checked {
        held: Box<sharing::Held>,
        facts: sharing::Facts,
    },
    WakeDescribed {
        device: String,
        number: u64,
        reported: Option<crate::protocol::WakeTest>,
        result: Result<crate::protocol::WakeDetails>,
    },
    OwnNetwork {
        own: crate::wake::OwnNetwork,
        connects: u64,
        number: u64,
    },
    WakeFinished {
        device: String,
        details: crate::protocol::WakeDetails,
        lifetime: CancellationToken,
        result: Option<crate::wake::Tested>,
    },
    #[cfg(feature = "host")]
    WakeRead {
        command: Command,
        own: crate::wake::OwnNetwork,
    },
    #[cfg(feature = "host")]
    WakeSignaled {
        command: Command,
        signal: Result<crate::protocol::WakeSignal>,
    },
    SessionDetails {
        device: String,
        result: Result<Value>,
    },
    DosiLive {
        turn: String,
        result: Result<Value>,
    },
    DosiAttachments {
        command: Command,
        canvas: Uuid,
        conversation: Option<String>,
        result: Result<Vec<crate::dosi::DosiAttachment>>,
    },
    Checkpoint {
        reply: oneshot::Sender<Result<crate::network::CheckpointCut>>,
        result: Result<crate::network::CheckpointCut>,
    },
    HeadlessControl {
        reply: oneshot::Sender<Result<()>>,
        result: Result<()>,
    },
    Subscribed {
        target: TerminalTarget,
        reply: oneshot::Sender<Result<Subscription>>,
        result: Result<Subscription>,
    },
}

#[derive(Clone)]
enum CanvasTarget {
    #[cfg(feature = "host")]
    Here {
        canvas: crate::canvas::CanvasHandle,
        chat: Option<crate::chat::ChatHandle>,
    },
    Remote(RemoteTerminal),
}

impl CanvasTarget {
    fn attach(
        &self,
        path: PathBuf,
        page: bool,
    ) -> Pin<Box<dyn Future<Output = std::result::Result<String, crate::text::Text>> + Send>> {
        let target = self.clone();
        Box::pin(async move {
            let file = crate::terminal::SentFile::read(path, false)
                .await
                .map_err(|error| error.text())?;
            match target {
                #[cfg(feature = "host")]
                Self::Here { canvas, .. } => canvas.attach(file, page).await,
                Self::Remote(terminal) => terminal
                    .attach(
                        file,
                        if page {
                            crate::network::FileUse::Page
                        } else {
                            crate::network::FileUse::Canvas
                        },
                    )
                    .await
                    .map_err(|error| error.text()),
            }
        })
    }

    fn canvas(
        &self,
        request: crate::canvas::CanvasRequest,
    ) -> Pin<
        Box<
            dyn Future<Output = std::result::Result<crate::canvas::CanvasAnswer, crate::text::Text>>
                + Send,
        >,
    > {
        match self {
            #[cfg(feature = "host")]
            Self::Here { canvas, .. } => {
                let canvas = canvas.clone();
                Box::pin(async move { canvas.request(request).await })
            }
            Self::Remote(terminal) => {
                let answer = terminal.canvas(request);
                Box::pin(async move {
                    let value = answer.await.map_err(|error| error.text())?;
                    serde_json::from_value::<crate::canvas::CanvasAnswer>(value)
                        .ok()
                        .filter(crate::canvas::CanvasAnswer::is_valid)
                        .ok_or_else(crate::protocol::other_version)
                })
            }
        }
    }

    #[cfg_attr(
        not(feature = "host"),
        expect(
            unused_variables,
            clippy::needless_pass_by_value,
            reason = "for a canvas of this computer"
        )
    )]
    fn document(
        &self,
        pipe: Uuid,
        key: String,
        name: String,
        person: Option<String>,
        consumer: Uuid,
    ) -> Pin<Box<dyn Future<Output = Result<crate::canvas::PipeEnds>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Here { canvas, chat } => {
                let (canvas, chat) = (canvas.clone(), chat.clone());
                let view = consumer.to_string();
                let person = person.unwrap_or_else(|| view.clone());
                Box::pin(async move {
                    match chat.filter(|_| key == crate::chat::CHAT_PIPE) {
                        Some(chat) => chat.attach(person, name).await,
                        None => canvas.document(&key, view, person, name, true).await,
                    }
                    .map_err(Error::Text)
                })
            }
            Self::Remote(terminal) => {
                let opened = terminal.document(pipe, key, name);
                Box::pin(opened)
            }
        }
    }
}

#[derive(Clone)]
enum TerminalTarget {
    #[cfg(feature = "host")]
    Local(TerminalSession),
    Remote(RemoteTerminal),
}

impl TerminalTarget {
    fn unsubscribe(&self, connection: Uuid) {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.unsubscribe(connection),
            Self::Remote(terminal) => terminal.unsubscribe(connection),
        }
    }

    fn subscribe(&self) -> Pin<Box<dyn Future<Output = Result<Subscription>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.subscribe()),
            Self::Remote(terminal) => Box::pin(terminal.subscribe()),
        }
    }

    fn checkpoint(
        &self,
        connection: Uuid,
    ) -> Pin<Box<dyn Future<Output = Result<crate::network::CheckpointCut>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.checkpoint(connection)),
            Self::Remote(terminal) => Box::pin(terminal.checkpoint(connection)),
        }
    }

    fn focus(
        &self,
        connection: Uuid,
        focused: bool,
        returning: bool,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.focus(connection, focused, returning)),
            Self::Remote(terminal) => {
                let result = terminal.focus(connection, focused, returning);
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    fn read(&self, history: bool) -> Pin<Box<dyn Future<Output = Result<String>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.read(history)),
            Self::Remote(terminal) => Box::pin(terminal.read(history)),
        }
    }

    fn paste(
        &self,
        paste: crate::terminal::Paste,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => {
                let terminal = terminal.clone();
                Box::pin(async move {
                    if let crate::terminal::Paste::Files(paths) = &paste {
                        crate::terminal::all_there(paths.clone()).await?;
                    }
                    terminal.paste(paste).await
                })
            }
            Self::Remote(terminal) => {
                let terminal = terminal.clone();
                Box::pin(async move {
                    match paste {
                        crate::terminal::Paste::Picture(picture) => {
                            terminal.paste_picture(picture).await
                        }
                        crate::terminal::Paste::Files(paths) => {
                            if paths.len() > crate::terminal::MOST_PASTED_FILES {
                                return Err(Error::Refused(text!(
                                    "Kodosi sends up to {most} files at a time to a session of another computer.",
                                    most = crate::terminal::MOST_PASTED_FILES
                                )));
                            }
                            let mut files = Vec::with_capacity(paths.len());
                            for path in paths {
                                files.push(crate::terminal::SentFile::read(path, true).await?);
                            }
                            terminal.paste_files(files).await
                        }
                    }
                })
            }
        }
    }

    fn send_input(&self, bytes: Bytes) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.send_input(bytes)),
            Self::Remote(terminal) => Box::pin(terminal.send_input(bytes)),
        }
    }

    fn type_line(
        &self,
        text: String,
        message: bool,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        let target = self.clone();
        Self::type_with(text, move |bytes| target.write(bytes, message))
    }

    fn type_with<F: Future<Output = Result<()>> + Send + 'static>(
        text: String,
        write: impl Fn(Bytes) -> F + Send + 'static,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        let typed = write(Bytes::from(text));
        Box::pin(async move {
            typed.await?;
            tokio::time::sleep(ENTER_PAUSE).await;
            match write(Bytes::from_static(b"\r")).await {
                Err(error) if waits_for_a_person(&error) => Err(Error::EnterHeld),
                result => result,
            }
        })
    }

    fn write(
        &self,
        bytes: Bytes,
        message: bool,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        if !message {
            return self.send_input(bytes);
        }
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.message(bytes)),
            Self::Remote(terminal) => {
                let result = terminal.control(
                    None,
                    TerminalControl::Message {
                        bytes: bytes.to_vec(),
                    },
                );
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    fn change_agent(
        &self,
        change: crate::agents::AgentSettings,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(_) => Box::pin(async {
                Err(Error::Invalid(
                    "expected a terminal on another computer".to_owned(),
                ))
            }),
            Self::Remote(terminal) => {
                let result = terminal.control(
                    None,
                    TerminalControl::Agent {
                        change: Box::new(change),
                    },
                );
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    fn ask_changes(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(_) => Box::pin(async {
                Err(Error::Invalid(
                    "expected a terminal on another computer".to_owned(),
                ))
            }),
            Self::Remote(terminal) => {
                let result = terminal.control(None, TerminalControl::Changes);
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    fn end(&self, closing: bool) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) if closing => Box::pin(terminal.close()),
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.interrupt()),
            Self::Remote(terminal) => {
                let result = terminal.control(
                    None,
                    if closing {
                        TerminalControl::Close
                    } else {
                        TerminalControl::Interrupt
                    },
                );
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    fn resize(
        &self,
        connection: Uuid,
        size: TerminalSize,
        geometry: Option<TerminalPixelGeometry>,
        claim: bool,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.resize(connection, size, geometry, claim)),
            Self::Remote(terminal) => {
                let result = terminal.control(
                    Some(connection),
                    TerminalControl::Resize {
                        rows: size.rows(),
                        cols: size.cols(),
                        width_pixels: geometry.map_or(0, TerminalPixelGeometry::width_pixels),
                        height_pixels: geometry.map_or(0, TerminalPixelGeometry::height_pixels),
                        cell_width_pixels: geometry
                            .map_or(0, TerminalPixelGeometry::cell_width_pixels),
                        cell_height_pixels: geometry
                            .map_or(0, TerminalPixelGeometry::cell_height_pixels),
                        claim,
                    },
                );
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }
}

fn connected(entry: &SessionEntry) -> bool {
    matches!(
        entry.connection_state,
        ConnectionState::Local | ConnectionState::Connected
    )
}

fn reads_title(entry: &SessionEntry) -> bool {
    connected(entry) && entry.status == SessionStatus::Running
}

fn calls(entry: &SessionEntry) -> bool {
    entry.is_owner || connected(entry)
}

#[cfg(feature = "host")]
fn folder_word(folder: &Path, home: Option<&Path>) -> String {
    if home == Some(folder) {
        return "~".to_owned();
    }
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn reported_by_host(entry: &SessionEntry) -> bool {
    entry.kind == SessionKind::Remote && entry.is_owner
}

fn waits_for_a_person(error: &Error) -> bool {
    let words = error.text();
    [
        crate::terminal::someone_typing(),
        crate::terminal::agent_asks(),
    ]
    .iter()
    .any(|refusal| refusal.words() == words.words())
}

fn reachable(entry: &SessionEntry) -> bool {
    !matches!(
        entry.status,
        SessionStatus::Offline | SessionStatus::Reconnecting
    )
}

fn forget_stale_title(entry: &mut SessionEntry, shared: Option<&TerminalStatus>) {
    if shared.is_some_and(|status| status.program != entry.title_program) {
        entry.title = None;
        entry.title_program = None;
    }
}

fn works(entry: &SessionEntry) -> bool {
    entry.status != SessionStatus::Closing
        && entry.program_status.as_ref().map_or_else(
            || {
                reads_title(entry)
                    && entry
                        .title
                        .as_deref()
                        .is_some_and(crate::terminal::title_spins)
            },
            |status| status.state == crate::terminal::ProgramState::Working,
        )
}

fn waits(entry: &SessionEntry) -> Option<crate::terminal::Waiting> {
    let closing = entry.status == SessionStatus::Closing;
    entry
        .program_status
        .as_ref()
        .and_then(|status| status.state.waiting(closing))
}

// Without matching owner and computer, a session from anyone else could take this one's place.
fn continues(entry: &SessionEntry, id: &str, owner: Option<&str>, host: Option<&str>) -> bool {
    entry.restored_from.as_deref() == Some(id)
        && (entry.kind == SessionKind::Local
            || entry.owner_user_id.as_deref() == owner && entry.host_device_id.as_deref() == host)
}

fn account(user: Option<&str>) -> &str {
    user.unwrap_or_default()
}

fn keep_newest<T>(items: &mut Vec<T>, id: impl Fn(&T) -> &str) {
    let mut newest = BTreeSet::new();
    items.reverse();
    items.retain(|item| newest.insert(id(item).to_owned()));
    items.reverse();
}

fn show_program(entry: &mut SessionEntry) {
    entry.working = works(entry);
    entry.waiting = waits(entry);
    entry.activity = activity(entry);
}

fn activity(entry: &SessionEntry) -> Option<String> {
    entry
        .program_status
        .as_ref()
        .and_then(crate::terminal::ProgramStatus::caption)
        .or_else(|| {
            entry
                .title
                .as_deref()
                .and_then(crate::terminal::title_words)
                .filter(|words| *words != entry.name)
        })
}

struct Shown {
    lifetime: CancellationToken,
    ids: BTreeSet<String>,
    watching: bool,
    on_screen: bool,
}

struct Reconnect {
    incarnation: Uuid,
    failures: u32,
    next: tokio::time::Instant,
    connected: Option<tokio::time::Instant>,
    failure: crate::diagnostics::Repeats,
}

struct Starting {
    answer: Value,
    until: tokio::time::Instant,
    opens_chat: bool,
}

impl Reconnect {
    fn delay(failures: u32) -> Duration {
        crate::network::stagger(Duration::from_millis(250 << failures.min(7)))
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalNotice {
    session_id: Uuid,
    incarnation_id: Uuid,
    online: bool,
    status: Option<TerminalStatus>,
}

struct Runtime {
    host: Option<crate::HostKind>,
    #[cfg(feature = "host")]
    config: Config,
    #[cfg(feature = "host")]
    launcher: Arc<crate::agents::Launcher>,
    #[cfg(feature = "host")]
    services: crate::canvas::CanvasServices,
    #[cfg(feature = "host")]
    links: crate::chat::Links,
    #[cfg(feature = "host")]
    dosi: crate::dosi::Engine,
    #[cfg(not(feature = "host"))]
    dosi: crate::dosi::Viewer,
    #[cfg(feature = "host")]
    dosi_canvas: Option<Box<dosi_canvas::DosiCanvas>>,
    #[cfg(feature = "host")]
    meeting: Option<meeting::Active>,
    #[cfg(feature = "host")]
    dosi_shown: dosi_canvas::Kept,
    dosi_canvases_told: Vec<SessionEntry>,
    notes: crate::notes::Notebook,
    speech: speech::Speech,
    #[cfg(feature = "host")]
    recent: crate::folders::Recent,
    #[cfg(feature = "host")]
    restore: restore::Restore,
    #[cfg(feature = "host")]
    look: look::HostLook,
    #[cfg(feature = "host")]
    power: power::Power,
    #[cfg(feature = "host")]
    mentions: messages::Mentions,
    #[cfg(feature = "host")]
    agent_changes: changes::AgentChanges,
    #[cfg(feature = "host")]
    restart: restart::Restart,
    person: Option<String>,
    network: BackendClient,
    events: broadcast::Sender<Event>,
    scope: Scope,
    #[cfg(feature = "host")]
    local: HashMap<Uuid, Local>,
    #[cfg(feature = "host")]
    creating: HashMap<Uuid, Command>,
    listed: HashMap<Uuid, RemoteSession>,
    pipes: HashMap<Uuid, pipes::Kept>,
    messages: HashMap<String, pipes::Unanswered>,
    coming: pictures::Coming,
    direct: HashMap<Uuid, mpsc::Sender<Event>>,
    remotes: HashMap<Uuid, SessionEntry>,
    starting: HashMap<Uuid, Starting>,
    connections: HashMap<Uuid, RemoteTerminal>,
    opening: HashMap<Uuid, Opening>,
    views: HashMap<Uuid, HashMap<Uuid, CancellationToken>>,
    visible: HashMap<Uuid, Shown>,
    attention: attention::Attention,
    unread: unread::UnreadMarks,
    project_latest: HashMap<String, u64>,
    project_seen: project_seen::ProjectSeen,
    project_unread: unread::UnreadMarks,
    project_looked: BTreeSet<String>,
    faces: faces::Faces,
    order: order::Order,
    wakes: wake::Wakes,
    reconnect: HashMap<Uuid, Reconnect>,
    typing: HashMap<Uuid, usize>,
    inputs: u64,
    unsent: HashMap<Uuid, u64>,
    details: session_details::Details,
    dosi_watch: dosi::Watch,
    #[cfg(feature = "host")]
    dosi_live: watch::Sender<u64>,
    #[cfg(feature = "talk")]
    talk: talk::Talks,
    link_connects: u64,
    next_reconnects: tokio::time::Instant,
    pausing: Option<CancellationToken>,
    online: bool,
    consumers: HashMap<Uuid, sharing::Joined>,
    leaving: FuturesUnordered<WaitForCancellationFutureOwned>,
    approvals: BTreeMap<Uuid, sharing::Approval>,
    lane: sharing::Lane,
    #[cfg(feature = "host")]
    terminals_owner: Option<String>,
    #[cfg(feature = "host")]
    sign_in_origin: Option<Origin>,
    #[cfg(feature = "host")]
    publishing: BTreeSet<Uuid>,
    #[cfg(feature = "host")]
    retiring: BTreeSet<Uuid>,
    unpublishing: BTreeSet<Uuid>,
    administering: BTreeSet<Uuid>,
    jobs: JoinSet<Job>,
    changes: mpsc::Sender<SessionChange>,
    initializing: bool,
    auth_pending: bool,
    latest_auth: Option<Value>,
    cached_events: BTreeMap<String, Value>,
    catalog: std::sync::Mutex<catalog::Catalog>,
    answers: std::sync::Mutex<HashMap<String, Answer>>,
}

#[cfg(feature = "host")]
fn dosi_engine(
    config: &Config,
    launcher: &Arc<crate::agents::Launcher>,
) -> (crate::dosi::Engine, mpsc::Receiver<DosiMessage>) {
    crate::dosi::Engine::load(
        &config.data_root,
        &config.home,
        Arc::new(crate::dosi::Installed {
            launcher: Arc::clone(launcher),
            shell: commands::shell(config),
            home: config.home.clone(),
        }),
    )
}

pub async fn start(config: Config) -> Result<RuntimeHandle> {
    let network = BackendClient::new(BackendConfig {
        api_url: config.backend_url.clone(),
        issuer: config.oidc_issuer.clone(),
        client_id: config.oidc_client_id.clone(),
        scopes: config.oidc_scopes.clone(),
        data_root: config.data_root.clone(),
        secret_service: config.secret_service.clone(),
        isolated: config.isolated,
    })?;
    let network_events = network.events();
    let project_seen = project_seen::ProjectSeen::load(&config.data_root);
    let faces = faces::Faces::load(&config.data_root);
    let order = order::Order::load(&config.data_root);
    let wakes = wake::Wakes::load(&config.data_root);
    let scope = Scope {
        user: None,
        epoch: crate::identity::now_ms(),
        network_generation: network.generation(),
    };
    let (commands, receiver) = mpsc::channel(COMMAND_CAPACITY);
    let (events, _) = broadcast::channel(256);
    let (changes, change_rx) = mpsc::channel(128);
    let (stopped, stopped_rx) = watch::channel(false);
    let (client_count, clients) = watch::channel(0);
    #[cfg_attr(
        not(feature = "host"),
        expect(unused_variables, reason = "a viewer answers no calls")
    )]
    let (details_version, details_heard) = watch::channel(0);
    #[cfg(feature = "host")]
    let (dosi_live, dosi_live_heard) = watch::channel(0);
    #[cfg(feature = "talk")]
    let talk_line = Arc::new(TalkLine::default());
    let handle = RuntimeHandle {
        commands,
        events: events.clone(),
        stopped: stopped_rx,
        clients,
        input_budget: Arc::new(Semaphore::new(MAX_QUEUED_INPUT_BYTES)),
        consumer: Arc::new(Consumer::new(Origin::App)),
        #[cfg(feature = "host")]
        details: details_heard,
        #[cfg(feature = "host")]
        dosi_live: dosi_live_heard,
        #[cfg(feature = "talk")]
        talk: Arc::clone(&talk_line),
    };
    #[cfg(feature = "host")]
    let host_lock = crate::local_host::lock_data_root(&config.data_root).await?;
    #[cfg(not(feature = "host"))]
    drop(client_count);
    #[cfg(feature = "host")]
    let launcher = Arc::new(crate::agents::Launcher::load(
        &config.data_root,
        &config.home,
        &commands::shell(&config),
    ));
    #[cfg(feature = "host")]
    {
        let notes = crate::agents::notes_folder(&config.data_root);
        if let Err(error) = crate::agents::write_notes(&notes) {
            tracing::warn!(%error, "the note for agents was not written");
        }
        if config.manages_home()
            && let Err(error) = crate::agents::mount_antigravity_plugin(&config.home, &notes, false)
        {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not linked");
        }
    }
    #[cfg(feature = "host")]
    let restore = restore::Restore::load(&config.data_root);
    #[cfg(feature = "host")]
    let dosi_shown = dosi_canvas::Kept::load(&config.data_root);
    #[cfg(feature = "host")]
    let terminals_owner = restore.owner();
    #[cfg(feature = "host")]
    {
        crate::canvas::close_left(&config.data_root).await;
        restore.keep_returning(&config.data_root).await;
        remove_files(crate::terminal::pictures_root(&config.data_root)).await;
    }
    pictures::forget_all(&config.data_root).await;
    #[cfg(feature = "host")]
    let (dosi, dosi_messages) = dosi_engine(&config, &launcher);
    #[cfg(not(feature = "host"))]
    let (dosi, dosi_messages) = crate::dosi::Viewer::load(&config.data_root);
    let notes = crate::notes::Notebook::load(&config.data_root, cfg!(feature = "host"));
    #[cfg(feature = "host")]
    let services =
        crate::canvas::CanvasServices::new(&config.data_root, config.isolated, network.owner());
    #[cfg(feature = "host")]
    services.desktop.connect(&network);
    #[cfg(feature = "host")]
    network.answer_calls(handle.command_client(Origin::Device).answering());
    #[cfg(feature = "host")]
    let links = crate::chat::Links::serve(&config.data_root).await;
    #[cfg(feature = "host")]
    if let Some(servers) = links.codex_servers() {
        launcher.serve_codex(servers);
    }
    let runtime = Runtime {
        host: cfg!(feature = "host").then_some(config.host),
        pipes: HashMap::new(),
        messages: HashMap::new(),
        coming: pictures::Coming::new(&config.data_root),
        direct: HashMap::new(),
        #[cfg(feature = "host")]
        services,
        #[cfg(feature = "host")]
        links,
        #[cfg(feature = "host")]
        recent: crate::folders::Recent::load(&config.data_root),
        #[cfg(feature = "host")]
        restore,
        #[cfg(feature = "host")]
        look: look::HostLook::load(&config.data_root),
        #[cfg(feature = "host")]
        power: power::Power::load(&config.data_root),
        #[cfg(feature = "host")]
        mentions: messages::Mentions::default(),
        #[cfg(feature = "host")]
        agent_changes: changes::AgentChanges::default(),
        #[cfg(feature = "host")]
        restart: restart::Restart::default(),
        person: None,
        #[cfg(feature = "host")]
        config,
        #[cfg(feature = "host")]
        launcher,
        dosi,
        notes,
        speech: speech::Speech::default(),
        network,
        events,
        scope,
        #[cfg(feature = "host")]
        local: HashMap::new(),
        #[cfg(feature = "host")]
        creating: HashMap::new(),
        listed: HashMap::new(),
        remotes: HashMap::new(),
        starting: HashMap::new(),
        connections: HashMap::new(),
        opening: HashMap::new(),
        views: HashMap::new(),
        visible: HashMap::new(),
        attention: attention::Attention::default(),
        unread: unread::UnreadMarks::default(),
        project_latest: HashMap::new(),
        project_seen,
        project_unread: unread::UnreadMarks::default(),
        project_looked: BTreeSet::new(),
        faces,
        order,
        wakes,
        reconnect: HashMap::new(),
        typing: HashMap::new(),
        inputs: 0,
        unsent: HashMap::new(),
        details: session_details::Details::new(details_version),
        #[cfg(feature = "host")]
        dosi_canvas: None,
        #[cfg(feature = "host")]
        meeting: None,
        #[cfg(feature = "host")]
        dosi_shown,
        dosi_canvases_told: Vec::new(),
        dosi_watch: dosi::Watch::default(),
        #[cfg(feature = "host")]
        dosi_live,
        #[cfg(feature = "talk")]
        talk: talk::Talks::new(talk_line),
        link_connects: 0,
        next_reconnects: tokio::time::Instant::now(),
        pausing: None,
        online: true,
        consumers: HashMap::new(),
        leaving: FuturesUnordered::new(),
        approvals: BTreeMap::new(),
        lane: sharing::Lane::default(),
        #[cfg(feature = "host")]
        terminals_owner,
        #[cfg(feature = "host")]
        sign_in_origin: None,
        #[cfg(feature = "host")]
        publishing: BTreeSet::new(),
        #[cfg(feature = "host")]
        retiring: BTreeSet::new(),
        unpublishing: BTreeSet::new(),
        administering: BTreeSet::new(),
        jobs: JoinSet::new(),
        changes,
        initializing: true,
        auth_pending: false,
        latest_auth: None,
        cached_events: BTreeMap::new(),
        catalog: std::sync::Mutex::default(),
        answers: std::sync::Mutex::new(HashMap::new()),
    };
    #[cfg(feature = "host")]
    let server = crate::local_host::serve(
        handle.clone(),
        &host_lock,
        crate::local_host::HostDescription {
            pid: std::process::id(),
            kind: runtime.config.host,
        },
        client_count,
    )
    .await?;
    tokio::spawn(async move {
        #[cfg(feature = "host")]
        let _host_lock = host_lock;
        Box::pin(runtime.run(
            receiver,
            change_rx,
            network_events,
            dosi_messages,
            #[cfg(feature = "host")]
            Some(server),
        ))
        .await;
        let _ = stopped.send(true);
    });
    Ok(handle)
}

impl Runtime {
    fn event(&self, value: Value) -> Result<Event> {
        Event::new(self.scope.user.clone(), self.scope.epoch, value)
    }

    fn emit(&self, value: Value) {
        match self.event(value) {
            Ok(mut event) => {
                if let Some(request) = event.event.request_id() {
                    if event.event.is_answer() {
                        self.lane.ended(request);
                    }
                    let mut answers = self.answers();
                    let Some(answer) = answers.get(request) else {
                        tracing::debug!(
                            kind = event.event.kind(),
                            "an answer for a client that left was dropped"
                        );
                        return;
                    };
                    event.recipient = Some(answer.consumer);
                    if event.event.is_answer() {
                        answers.remove(request);
                    }
                }
                if matches!(
                    &event.event,
                    crate::EventBody::CanvasResult {
                        answer: crate::canvas::CanvasAnswer::DesktopTool { .. }
                            | crate::canvas::CanvasAnswer::Desktop { .. },
                        ..
                    }
                ) {
                    if let Some(queue) = event.recipient.and_then(|id| self.direct.get(&id)) {
                        drop(queue.try_send(event));
                    }
                    return;
                }
                self.send_event(event);
            }
            Err(error) => tracing::error!(%error, "invalid runtime event"),
        }
    }

    fn send_event(&self, event: Event) {
        self.send_waiting_list();
        drop(self.events.send(event));
    }

    fn send_waiting_list(&self) {
        self.send_list(catalog::Catalog::take);
    }

    fn send_list(
        &self,
        list: impl FnOnce(&mut catalog::Catalog, tokio::time::Instant) -> Option<Event>,
    ) {
        let list = list(&mut self.catalog(), tokio::time::Instant::now());
        if let Some(list) = list {
            drop(self.events.send(list));
        }
    }

    fn catalog(&self) -> std::sync::MutexGuard<'_, catalog::Catalog> {
        self.catalog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn answers(&self) -> std::sync::MutexGuard<'_, HashMap<String, Answer>> {
        self.answers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn command(
        &mut self,
        envelope: &CommandEnvelope,
        consumer: Uuid,
        lifetime: CancellationToken,
        origin: Origin,
    ) {
        let command = self.named(&envelope.command);
        let command = command.as_ref();
        let answered = crate::protocol::answers(command.operation());
        if answered && let Err(error) = self.expect_answer(command, consumer, lifetime.clone()) {
            self.refuse(command, consumer, &error);
            return;
        }
        let stale = envelope.account_epoch != self.scope.epoch
            || envelope.account_user_id != self.scope.user;
        let outcome = if stale
            && !matches!(
                command,
                Command::Visible { .. }
                    | Command::Presence { .. }
                    | Command::Lifecycle { .. }
                    | Command::NetworkChanged { .. }
                    | Command::Resync { .. }
                    | Command::Look { .. }
                    | Command::NotesSend { .. }
            ) {
            Err(Error::Stale)
        } else if origin != Origin::App
            && (command.is_speech()
                || matches!(
                    command,
                    Command::TalkStart {
                        speech: Some(_),
                        ..
                    }
                ))
        {
            Err(Error::Invalid(
                "Only the app can use speech settings.".into(),
            ))
        } else if origin != Origin::App && command.desktop_owner_only() {
            Err(Error::Invalid(
                "Use the Kodosi app to control a window.".to_owned(),
            ))
        } else if origin != Origin::App && command.from_recorder() {
            Err(Error::Invalid(
                "Only the recording app can write a meeting transcript.".to_owned(),
            ))
        } else {
            let requester = sharing::Requester {
                consumer,
                lifetime,
                origin,
            };
            self.admit(command, envelope.computer.as_deref(), requester)
        };
        if let Err(error) = outcome {
            if answered {
                self.error(command, &error);
            } else {
                tracing::debug!(%error, operation = command.operation(), "a message that gets no answer went nowhere");
            }
        }
    }

    fn expect_answer(
        &self,
        command: &Command,
        consumer: Uuid,
        lifetime: CancellationToken,
    ) -> Result<()> {
        let request = command.request_id();
        let mut answers = self.answers();
        if answers.contains_key(request) {
            return Err(Error::Invalid(
                "That request is already in progress.".to_owned(),
            ));
        }
        if answers
            .values()
            .filter(|answer| answer.consumer == consumer)
            .count()
            >= MAX_ANSWERS
        {
            return Err(Error::Busy);
        }
        answers.insert(
            request.to_owned(),
            Answer {
                consumer,
                lifetime,
                #[cfg(feature = "host")]
                recorder: None,
            },
        );
        drop(answers);
        Ok(())
    }

    fn refuse(&self, command: &Command, consumer: Uuid, error: &Error) {
        self.tell(consumer, answer(command, Err(error)));
    }

    fn tell(&self, consumer: Uuid, value: Value) {
        match self.event(value) {
            Ok(mut event) => {
                event.recipient = Some(consumer);
                self.send_event(event);
            }
            Err(error) => tracing::error!(%error, "invalid runtime event"),
        }
    }

    fn consumer_left(&mut self) {
        self.consumers
            .retain(|_, joined| !joined.lifetime.is_cancelled());
        #[cfg(feature = "host")]
        self.meeting_app_left();
    }

    fn know_consumer(&mut self, consumer: Uuid, origin: Origin, lifetime: &CancellationToken) {
        if let std::collections::hash_map::Entry::Vacant(known) = self.consumers.entry(consumer) {
            known.insert(sharing::Joined {
                origin,
                lifetime: lifetime.clone(),
            });
            self.leaving.push(lifetime.clone().cancelled_owned());
        }
    }

    fn prune_answers(&mut self) {
        self.answers()
            .retain(|_, answer| !answer.lifetime.is_cancelled());
        self.visible
            .retain(|_, shown| !shown.lifetime.is_cancelled());
    }

    fn session_entries(&self) -> impl Iterator<Item = &SessionEntry> {
        let entries = self.remotes.values().filter(|entry| !entry.dosi);
        #[cfg(feature = "host")]
        let entries = entries.chain(self.local.values().map(|local| &local.entry));
        entries
    }

    fn entries(&self) -> Vec<SessionEntry> {
        let mut entries: Vec<_> = self.session_entries().cloned().collect();
        entries.sort_by(|left, right| left.id.cmp(&right.id));
        self.order.sort(self.scope.user.as_deref(), &mut entries);
        for entry in &mut entries {
            show_program(entry);
        }
        entries
    }

    #[cfg(feature = "host")]
    fn sync_canvas(&mut self, id: &str) {
        let Ok(id) = Uuid::parse_str(id) else {
            return;
        };
        if self.sync_dosi_canvas(id) {
            return;
        }
        let Some(local) = self.local.get_mut(&id) else {
            return;
        };
        let canvas = local.terminal.canvas.current();
        if local.entry.canvas != canvas {
            local.entry.canvas = canvas;
            self.publish_catalog();
        }
    }

    fn publish_catalog(&mut self) {
        #[cfg(feature = "host")]
        self.check_meeting_target();
        let mut entries = self.entries();
        let watched = self.watched();
        let now = tokio::time::Instant::now();
        for entry in &entries {
            let id = &entry.id;
            let looked = watched.contains(id);
            let spinning = if entry.program_status.is_some() {
                Some(false)
            } else {
                reads_title(entry).then_some(entry.working)
            };
            if self.attention.spinner_stopped(id, spinning) && calls(entry) && !looked {
                self.attention.mark_here(id);
            }
            if !reported_by_host(entry) && reachable(entry) {
                self.attention
                    .observe(id, entry.waiting, calls(entry), looked, now);
            }
        }
        self.attention
            .retain(&entries.iter().map(|entry| entry.id.as_str()).collect());
        self.faces.follow(self.scope.user.as_deref(), &entries);
        if self.order.follow(self.scope.user.as_deref(), &entries) {
            self.order.sort(self.scope.user.as_deref(), &mut entries);
        }
        #[cfg(feature = "host")]
        for local in self.local.values() {
            local.tell_canvas_who_shares();
        }
        #[cfg(feature = "host")]
        self.share_marks();
        #[cfg(feature = "host")]
        self.follow_agents(&entries);
        #[cfg(feature = "host")]
        self.sessions_changed_for_restart();
        #[cfg(feature = "host")]
        self.tell_peers(&entries);
        #[cfg(feature = "host")]
        self.note_details(&self.session_details());
        let listing = self.listing(entries);
        self.send_list(|catalog, now| catalog.changed(listing, now));
        self.tell_dosi_canvases();
        self.call_started();
    }

    fn dosi_canvases(&self) -> Vec<SessionEntry> {
        let mut canvases = self
            .remotes
            .values()
            .filter(|entry| entry.dosi)
            .cloned()
            .collect::<Vec<_>>();
        #[cfg(feature = "host")]
        canvases.extend(self.dosi_canvas.as_ref().map(|canvas| canvas.entry.clone()));
        canvases.sort_by_cached_key(|entry| {
            (
                entry.kind == SessionKind::Remote,
                entry.host_name.as_deref().map(str::to_lowercase),
                entry.id.clone(),
            )
        });
        canvases
    }

    fn dosi_canvases_event(&self, canvases: Vec<SessionEntry>) -> Event {
        Event {
            account_user_id: self.scope.user.clone(),
            account_epoch: self.scope.epoch,
            event: crate::protocol::EventBody::DosiCanvases { canvases },
            recipient: None,
        }
    }

    fn tell_dosi_canvases(&mut self) {
        if self.dosi_canvases() != self.dosi_canvases_told {
            self.retell_dosi_canvases();
        }
    }

    fn retell_dosi_canvases(&mut self) {
        self.dosi_canvases_told = self.dosi_canvases();
        self.send_event(self.dosi_canvases_event(self.dosi_canvases_told.clone()));
    }

    fn publish_asked_catalog(&mut self) {
        self.catalog().ask();
        if !self.dosi_canvases().is_empty() {
            self.retell_dosi_canvases();
        }
        self.publish_catalog();
    }

    fn listing(&self, mut sessions: Vec<SessionEntry>) -> catalog::Listing {
        for entry in &mut sessions {
            entry.attention = self.attention.signed(&entry.id);
            entry.unread = self.unread.contains(&entry.id);
            self.faces.present(self.scope.user.as_deref(), entry);
        }
        catalog::Listing {
            user: self.scope.user.clone(),
            epoch: self.scope.epoch,
            sessions,
        }
    }

    fn call_started(&mut self) {
        let now = tokio::time::Instant::now();
        for (id, wait) in self.attention.take_started() {
            #[cfg(feature = "talk")]
            self.talk_news(&id, wait);
            if let Some(cue) = self.attention.call(&id, wait, now) {
                self.emit(json!({"type":"term.attention", "sessionId":id, "cue":cue}));
            }
        }
    }

    fn person_changed(&mut self) {
        let Some(present) = self.attention.person_changed() else {
            return;
        };
        if present {
            #[cfg(feature = "host")]
            self.postpone_restart();
            return;
        }
        let now = tokio::time::Instant::now();
        for (id, cue) in self.attention.call_waits(now) {
            self.emit(json!({"type":"term.attention", "sessionId":id, "cue":cue}));
        }
    }

    #[cfg(feature = "host")]
    fn share_marks(&self) {
        for (id, local) in &self.local {
            let marked = self.attention.marked_state(&id.to_string());
            local
                .marked
                .send_if_modified(|shared| std::mem::replace(shared, marked) != marked);
        }
    }

    fn watched(&self) -> BTreeSet<String> {
        self.visible
            .iter()
            .filter(|(client, shown)| {
                shown.watching && !shown.lifetime.is_cancelled() && self.attention.looks(client)
            })
            .flat_map(|(_, shown)| shown.ids.iter().cloned())
            .collect()
    }

    fn attend(&mut self) {
        if let Some(presence) = self.attention.changed_presence() {
            self.network.inner.link.present(presence);
        }
        self.person_changed();
        let watched = self.watched();
        let now = tokio::time::Instant::now();
        let ended = self.attention.look(&watched);
        if self.attention.settle(now, &watched) || ended {
            self.publish_catalog();
        }
        self.tell_seen(&watched, now);
        for id in self.unread.look(&watched, now) {
            if let Ok(id) = Uuid::parse_str(&id) {
                self.take_back_mark(crate::network::Marked::Session(id));
            }
        }
        self.take_back_projects(now);
    }

    fn take_back_projects(&mut self, now: tokio::time::Instant) {
        for id in self.project_unread.look(&self.project_looked, now) {
            if let Ok(id) = Uuid::parse_str(&id) {
                self.take_back_mark(crate::network::Marked::Project(id));
            }
        }
    }

    fn take_back_mark(&mut self, marked: crate::network::Marked) {
        let network = self.network.clone();
        self.spawn(async move {
            Completion::TakenBack {
                marked,
                result: network.mark(marked, false).await.map_err(Error::from),
            }
        });
    }

    fn tell_seen(&mut self, watched: &BTreeSet<String>, now: tokio::time::Instant) {
        for id in self.attention.to_tell(watched, now) {
            let Some(connection) = self.streaming(&id) else {
                continue;
            };
            let seen = connection.control(None, TerminalControl::Seen);
            tokio::spawn(async move {
                if let Err(error) = seen.await {
                    tracing::debug!(%error, "a terminal did not hear that its person saw it");
                }
            });
            self.attention.told(&id, now);
        }
    }

    fn streaming(&self, id: &str) -> Option<&RemoteTerminal> {
        Uuid::parse_str(id)
            .ok()
            .filter(|terminal| self.streams(*terminal))
            .and_then(|terminal| self.connections.get(&terminal))
    }

    fn shown(&self, id: Uuid) -> bool {
        let key = id.to_string();
        self.views.get(&id).is_some_and(|consumers| {
            consumers.iter().any(|(consumer, lifetime)| {
                !lifetime.is_cancelled()
                    && self
                        .visible
                        .get(consumer)
                        .is_none_or(|shown| shown.ids.contains(&key))
            })
        })
    }

    fn follow_views(&self) {
        for id in self.views.keys() {
            self.follow_view(*id);
        }
    }

    fn follow_view(&self, id: Uuid) {
        if let Some(connection) = self
            .connections
            .get(&id)
            .filter(|connection| !connection.is_closed())
        {
            connection.show(self.shown(id));
        }
    }

    fn connect_shown(&mut self) {
        let due = self
            .views
            .keys()
            .copied()
            .filter(|id| self.shown(*id) && self.due(*id))
            .collect::<Vec<_>>();
        for id in due {
            self.connect(id);
        }
    }

    fn due(&self, id: Uuid) -> bool {
        let blocked = self
            .remotes
            .get(&id)
            .is_some_and(|entry| entry.connection_state == ConnectionState::Blocked);
        if blocked || self.serves(&id) || self.opening.contains_key(&id) {
            return false;
        }
        self.connections
            .get(&id)
            .filter(|connection| !connection.is_closed())
            .map_or_else(
                || !self.reconnect.contains_key(&id),
                RemoteTerminal::is_paused,
            )
    }

    fn current(&self, id: Uuid, incarnation: Uuid, instance_id: Uuid) -> bool {
        self.connections.get(&id).is_some_and(|connection| {
            connection.incarnation_id == incarnation && connection.instance_id == instance_id
        })
    }

    fn connect(&mut self, id: Uuid) {
        let command = Command::OpenRemote {
            request_id: Uuid::now_v7().to_string(),
            session_id: id.to_string(),
        };
        match self.open_remote(id, command) {
            Ok(()) => {
                if let Some(opening) = self.opening.get_mut(&id) {
                    opening.commands.clear();
                }
            }
            Err(_) => {
                if let Some(retry) = self.reconnect.get_mut(&id) {
                    retry.failures = retry.failures.saturating_add(1);
                    retry.next = tokio::time::Instant::now() + Reconnect::delay(retry.failures);
                }
            }
        }
    }

    fn see(&mut self, consumer: Uuid, shown: Shown) {
        self.visible.insert(consumer, shown);
        self.follow_views();
        self.connect_shown();
        if self.restate_kept() {
            self.publish_catalog();
        }
        self.attend();
    }

    fn restate_kept(&mut self) -> bool {
        let kept = self
            .views
            .keys()
            .copied()
            .filter(|id| self.keeps_screen(*id))
            .collect::<Vec<_>>();
        let mut changed = false;
        for id in kept {
            let status = self.remote_status(id, self.host_online(id));
            if let Some(entry) = self.remotes.get_mut(&id)
                && entry.status != status
            {
                entry.status = status;
                changed = true;
            }
        }
        changed
    }

    fn ready_event(&self) -> Value {
        json!({"type":"system.ready", "protocolVersion":crate::protocol::VERSION, "host":self.host,
            "awaySeconds":crate::protocol::PRESENCE_AWAY_SECONDS})
    }

    fn snapshot_events(&self) -> Result<Vec<Event>> {
        let mut events = Vec::new();
        for value in [
            self.ready_event(),
            self.auth_event(),
            self.connection_event(),
        ] {
            events.push(self.event(value)?);
        }
        events.push(self.listing(self.entries()).event());
        events.push(self.event(self.dosi.snapshot())?);
        #[cfg(feature = "host")]
        events.push(self.event(self.meeting_state())?);
        #[cfg(feature = "talk")]
        if let Some(state) = self.talk.snapshot() {
            events.push(self.event(state)?);
        }
        events.push(self.dosi_canvases_event(self.dosi_canvases()));
        events.push(self.event(self.power_event())?);
        events.push(self.event(self.notes_state())?);
        events.push(self.event(self.speech.state())?);
        for value in self.cached_events.values() {
            events.push(self.event(value.clone())?);
        }
        Ok(events)
    }

    fn connection_event(&self) -> Value {
        json!({"type":"connection.state", "online":self.online})
    }

    fn publish_connection(&mut self) {
        let restoring = self.latest_auth.as_ref().is_some_and(|event| {
            event["type"] == "auth.restoring"
                && matches!(event["reason"].as_str(), Some("offline" | "unavailable"))
        });
        let online = !restoring
            && self
                .network
                .inner
                .link
                .down_since()
                .is_none_or(|since| since.elapsed() < crate::network::RECONNECT_WAIT);
        if online != self.online {
            self.online = online;
            self.emit(self.connection_event());
            self.publish_power();
            self.notes_account();
        }
    }

    fn auth_event(&self) -> Value {
        if let Some(event) = &self.latest_auth {
            return event.clone();
        }
        match self.network.identity() {
            Some(identity) if self.scope.user.as_ref() == Some(&identity.user_id) => self
                .network
                .ready_event(&identity.user_id, identity.enrolled),
            None if !self.initializing => self
                .network
                .restoring_event()
                .unwrap_or_else(|| json!({"type":"auth.required", "reason":"signedOut"})),
            _ => json!({"type":"auth.finalizing"}),
        }
    }

    fn in_scope(&self, scope: &Scope) -> bool {
        scope == &self.scope
            && scope.network_generation == self.network.generation()
            && scope.user == self.network.identity().map(|identity| identity.user_id)
    }

    fn job_capacity(&self) -> Result<()> {
        if self.jobs.len() < MAX_JOBS {
            Ok(())
        } else {
            tracing::warn!(
                jobs = MAX_JOBS,
                "every job of the host runs, so a step waits for none"
            );
            Err(Error::Busy)
        }
    }

    #[cfg(feature = "host")]
    fn find_account(&mut self, id: Uuid, program: Option<&str>) {
        let Some(agent) = program.and_then(crate::agents::Agent::named) else {
            return;
        };
        let Some(local) = self.local.get(&id) else {
            return;
        };
        let terminal = local.terminal.clone();
        let launcher = Arc::clone(&self.launcher);
        let home = self.config.home.clone();
        self.spawn(async move {
            let foreground = terminal
                .foreground(agent.shown_variable())
                .await
                .unwrap_or_default();
            let outside = agent.started_without_note(
                &foreground.arguments,
                foreground.variable.as_deref(),
                &launcher.notes(),
            );
            let settings = agent.started_with(&foreground.arguments);
            let folder = agent.account_folder(&home, foreground.variable);
            let note = if agent == crate::agents::Agent::Copilot {
                folder.as_deref().and_then(|folder| {
                    let note = crate::agents::copilot_chat_note(folder);
                    if let Some(note) = &note {
                        tracing::warn!(%id, folder = %folder.display(), %note, "Copilot CLI chat cannot open");
                    }
                    note
                })
            } else {
                None
            };
            let account = match &folder {
                Some(folder) => launcher.account_of(agent, folder).await,
                None => None,
            };
            Completion::Account {
                id,
                group: foreground.group,
                account,
                folder,
                agent,
                outside,
                note,
                settings,
            }
        });
    }

    fn spawn(&mut self, future: impl Future<Output = Completion> + Send + 'static) {
        let scope = self.scope.clone();
        self.jobs.spawn(async move {
            Job {
                scope,
                completion: future.await,
            }
        });
    }

    fn catch_up(&mut self) {
        if self.faces.expire(tokio::time::Instant::now()) {
            self.publish_catalog();
        }
        self.prune_views();
        self.prune_answers();
        self.expire_approvals();
        self.advance_lane();
        self.keep_pipes();
        self.expire_messages();
        self.expire_pictures();
        if tokio::time::Instant::now() >= self.next_reconnects {
            self.reconnect_views();
        }
        self.publish_connection();
        self.attend();
        self.watch_details();
        self.watch_dosi();
        #[cfg(feature = "talk")]
        self.talk_tick();
        self.send_list(catalog::Catalog::take_due);
    }

    fn next_deadline(&self) -> Option<tokio::time::Instant> {
        let link = &self.network.inner.link;
        let reconnects = if link.connects() == self.link_connects {
            self.waiting_views().map(|(_, next)| next).min()
        } else {
            Some(self.next_reconnects)
        };
        let offline = link
            .down_since()
            .filter(|_| self.online)
            .map(|since| since + crate::network::RECONNECT_WAIT);
        let watched = self.watched();
        let attention = self
            .attention
            .due(&watched, |id| self.streaming(id).is_some());
        [
            reconnects.map(|at| at.max(self.next_reconnects)),
            offline,
            attention,
            self.unread.due(&watched),
            self.project_unread.due(&self.project_looked),
            self.pipes_due(),
            self.catalog().due(),
            self.faces.due(),
            self.approvals_due(),
            self.details_due(),
            self.dosi_due(),
            #[cfg(feature = "talk")]
            self.talk.due(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    async fn run(
        mut self,
        mut requests: mpsc::Receiver<Request>,
        mut changes: mpsc::Receiver<SessionChange>,
        mut network_events: broadcast::Receiver<BackendEvent>,
        mut dosi_messages: mpsc::Receiver<DosiMessage>,
        #[cfg(feature = "host")] server: Option<crate::local_host::LocalServer>,
    ) {
        let mut for_update = false;
        let mut dosi_open = true;
        let mut sign_ins = self.network.hear_sign_ins();
        #[cfg(feature = "host")]
        self.keep_dosi_canvas();
        self.emit(self.ready_event());
        self.notes_account();
        let network = self.network.clone();
        self.spawn(async move {
            Completion::Initialized(network.initialize().await.map_err(Error::from))
        });
        let mut link = self.network.inner.link.ups_and_downs();
        let timer = tokio::time::sleep_until(tokio::time::Instant::now());
        tokio::pin!(timer);
        let mut retry = tokio::time::interval(Duration::from_secs(5));
        retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            if self.synchronize_account().is_err() {
                break;
            }
            self.catch_up();
            let due = self.next_deadline();
            let background = self.network.inner.link.in_background();
            if let Some(at) = due
                && timer.deadline() != at
            {
                timer.as_mut().reset(at);
            }
            tokio::select! {
                request = requests.recv() => {
                    if self.synchronize_account().is_err() { break; }
                    match request {
                        None => break,
                        Some(Request::Shutdown { update }) => {
                            for_update = update;
                            break;
                        }
                        Some(Request::Command { envelope, consumer, lifetime, origin }) => {
                            if !lifetime.is_cancelled() {
                                self.know_consumer(consumer, origin, &lifetime);
                                self.command(&envelope, consumer, lifetime, origin);
                            }
                        }
                        Some(Request::TerminalCommand { envelope, connection, reply }) => {
                            if envelope.account_epoch != self.scope.epoch || envelope.account_user_id != self.scope.user {
                                drop(reply.send(Err(Error::Stale)));
                            } else {
                                self.terminal_command(&envelope.command, connection, reply);
                            }
                        }
                        Some(request) => self.request(request),
                    }
                }
                change = changes.recv() => {
                    if let Some(change) = change { self.change(change); }
                }
                message = dosi_messages.recv(), if dosi_open => {
                    match message {
                        Some(message) => self.dosi_message(message),
                        None => dosi_open = false,
                    }
                }
                answer = self.notes.said() => self.notes_answer(answer),
                Some(message) = self.speech.receive() => self.speech_message(message),
                message = talk_message(
                    #[cfg(feature = "talk")]
                    &mut self.talk,
                ) => {
                    #[cfg(feature = "talk")]
                    self.talk_message(message);
                    #[cfg(not(feature = "talk"))]
                    let () = message;
                }
                event = network_events.recv() => {
                    match event {
                        Ok(event) => self.network_event(event),
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let internal = || Uuid::now_v7().to_string();
                            for command in [Command::RefreshAuth { request_id: internal() }, Command::RefreshDevices { request_id: internal() }, Command::RefreshFriends { request_id: internal() }, Command::ListProjects { request_id: internal() }, Command::ListSessions { request_id: internal() }] {
                                self.refresh(command);
                            }
                        },
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                job = self.jobs.join_next(), if !self.jobs.is_empty() => {
                    match job {
                        Some(Ok(job)) => self.complete(job),
                        Some(Err(error)) => {
                            tracing::error!(%error, "runtime operation failed");
                        }
                        None => {},
                    }
                }
                Some(()) = self.leaving.next() => self.consumer_left(),
                Some(sign_in) = sign_ins.recv() => self.sign_in_asked(sign_in),
                Ok(()) = link.changed() => {}
                () = &mut timer, if due.is_some() => {}
                _ = retry.tick(), if !background => { #[cfg(feature = "host")] { self.dosi.check_fresh(); self.keep_dosi_canvas(); self.publish_locals(); self.retire_publications(); self.remember_conversations(); self.save_terminals(HashMap::new()); self.check_mentions(); self.tell_mentions(); self.type_agent_changes(); self.continue_restored(); self.count_branches(); self.follow_installs(); self.tell_restart(); } self.started_remotes(); self.ask_wakes(); }
            }
        }
        self.send_waiting_list();
        #[cfg(feature = "host")]
        if let Some(server) = server {
            server.shutdown().await;
        }
        requests.close();
        if tokio::time::timeout(Duration::from_secs(12), self.stop(for_update))
            .await
            .is_err()
        {
            tracing::warn!("runtime shutdown exceeded 12s; finishing exit");
        }
    }

    async fn stop(&mut self, _for_update: bool) {
        let notes = self.notes.shutdown();
        self.jobs.abort_all();
        while let Some(job) = self.jobs.join_next().await {
            #[cfg(feature = "host")]
            if let Ok(Job {
                completion:
                    Completion::Created {
                        result: Ok(started),
                        ..
                    },
                ..
            }) = job
            {
                drop(started);
            }
            #[cfg(not(feature = "host"))]
            drop(job);
        }
        for opening in self.opening.values() {
            opening.cancellation.cancel();
        }
        for terminal in self.connections.values() {
            terminal.disconnect();
        }
        self.connections.clear();
        #[cfg(feature = "host")]
        {
            self.finish_meeting(false);
            self.dosi.shutdown();
        }
        #[cfg(feature = "host")]
        self.save_terminals(self.agent_lines().await);
        #[cfg(feature = "host")]
        self.save_screens().await;
        #[cfg(feature = "host")]
        self.stop_locals().await;
        #[cfg(feature = "host")]
        self.links.shutdown().await;
        #[cfg(feature = "host")]
        self.stop_dosi_canvas().await;
        #[cfg(feature = "host")]
        self.launcher.release_all_quiet().await;
        #[cfg(feature = "host")]
        if self.config.manages_home()
            && let Err(error) = crate::agents::unmount_antigravity_plugin(
                &self.config.home,
                &crate::agents::notes_folder(&self.config.data_root),
            )
        {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not removed");
        }
        #[cfg(feature = "host")]
        self.services.close().await;
        #[cfg(feature = "host")]
        crate::canvas::close_left(&self.config.data_root).await;
        #[cfg(feature = "host")]
        remove_files(crate::terminal::pictures_root(&self.config.data_root)).await;
        #[cfg(feature = "host")]
        self.restore.finish(_for_update).await;
        #[cfg(feature = "host")]
        self.dosi_shown.saved().await;
        #[cfg(feature = "host")]
        self.look.saved().await;
        #[cfg(feature = "host")]
        self.power.saved().await;
        self.project_seen.saved().await;
        self.faces.saved().await;
        self.order.saved().await;
        self.wakes.saved().await;
        notes.await;
        self.network.shutdown().await;
    }

    fn dosi_message(&mut self, message: DosiMessage) {
        let mut out = crate::dosi::Output::default();
        self.dosi.handle(message, &mut out);
        self.dosi_output(out);
    }

    #[cfg(feature = "host")]
    async fn stop_locals(&self) {
        let mut stopping = JoinSet::new();
        for local in self.local.values() {
            stopping.spawn(local.stop(local.comes_back()));
        }
        while stopping.join_next().await.is_some() {}
    }

    #[cfg(feature = "host")]
    async fn agent_lines(&self) -> HashMap<Uuid, restore::AgentLine> {
        let mut asking = JoinSet::new();
        for (id, local) in &self.local {
            if let Some(program) = local.entry.program.clone().filter(|_| local.comes_back()) {
                let (id, terminal, home) = (*id, local.terminal.clone(), self.config.home.clone());
                let folder = local.entry.working_dir.clone().map(PathBuf::from);
                let notes = self.launcher.notes();
                let changed = local.changed.clone();
                asking.spawn(async move {
                    (
                        id,
                        restore::agent_line(terminal, program, home, notes, folder, changed).await,
                    )
                });
            }
        }
        let mut lines = HashMap::new();
        let answered = tokio::time::timeout(AGENT_ANSWER, async {
            while let Some(answer) = asking.join_next().await {
                if let Ok((id, Some(line))) = answer {
                    lines.insert(id, line);
                }
            }
        })
        .await;
        if answered.is_err() {
            tracing::warn!("an agent conversation was not found before the host stopped");
        }
        lines
    }

    #[cfg(feature = "host")]
    fn remember_conversations(&mut self) {
        let now = tokio::time::Instant::now();
        let mut asking = Vec::new();
        for (id, local) in &mut self.local {
            let Some(program) = local.entry.program.clone().filter(|program| {
                crate::agents::Agent::named(program)
                    .is_some_and(|agent| agent.home().is_some() || agent.runs_in_chat())
            }) else {
                continue;
            };
            if local.comes_back() && local.conversation.ask(now) {
                let folder = local.entry.working_dir.clone().map(PathBuf::from);
                asking.push((
                    *id,
                    local.terminal.clone(),
                    program,
                    folder,
                    local.changed.clone(),
                ));
            }
        }
        let notes = self.launcher.notes();
        for (id, terminal, program, folder, changed) in asking {
            let (home, notes) = (self.config.home.clone(), notes.clone());
            self.spawn(async move {
                let line =
                    restore::agent_line(terminal, program.clone(), home, notes, folder, changed)
                        .await;
                Completion::Conversation { id, program, line }
            });
        }
    }

    #[cfg(feature = "host")]
    async fn save_screens(&self) {
        let mut asking = JoinSet::new();
        for (id, local) in &self.local {
            if local.comes_back() {
                let (id, history) = (*id, local.terminal.primary_history());
                asking.spawn(async move { (id, history.await) });
            }
        }
        let mut screens = Vec::new();
        while let Some(answer) = asking.join_next().await {
            if let Ok((id, Ok(screen))) = answer {
                screens.push((id, screen));
            }
        }
        self.restore.keep_screens(screens);
    }

    #[cfg(feature = "host")]
    fn save_terminals(&mut self, mut lines: HashMap<Uuid, restore::AgentLine>) {
        let notes = self.launcher.notes();
        let now = tokio::time::Instant::now();
        let mut ids = self
            .local
            .iter()
            .filter(|(_, local)| local.comes_back())
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        let live = ids
            .into_iter()
            .map(|id| {
                let local = &self.local[&id];
                let line = restore::chosen_line(lines.remove(&id), &local.conversation, now)
                    .or_else(|| {
                        local
                            .entry
                            .program
                            .as_deref()
                            .and_then(|program| restore::usual_line(program, &notes))
                    });
                let quiet_settings = line.as_ref().and_then(|_| {
                    if local.entry.program.as_deref() == Some(crate::agents::Agent::Copilot.name())
                    {
                        self.launcher.quiet_settings_of(id)
                    } else {
                        local.conversation.quiet_settings(now)
                    }
                });
                let chat = line
                    .as_ref()
                    .filter(|_| local.entry.face == Some(crate::terminal::TerminalFace::Chat))
                    .and(local.entry.program.as_deref())
                    .and_then(crate::agents::Agent::named);
                let canvas = local.terminal.canvas.saved();
                restore::Saved {
                    id,
                    name: local.entry.name.clone(),
                    folder: local.entry.working_dir.clone(),
                    sharing: local.wanted.clone().or_else(|| {
                        restore::Sharing::of(
                            local.entry.owner_user_id.as_ref(),
                            local.entry.project_id.as_ref(),
                            &local.entry.shared_with,
                        )
                    }),
                    owner: self.terminals_owner.clone(),
                    line,
                    worktree: local.worktree.clone(),
                    files: (local.files.0 != id).then_some(local.files.0),
                    canvas: canvas.paths,
                    canvas_pick: canvas.preferred,
                    browser: canvas.browser,
                    screen: canvas.screen,
                    chat,
                    quiet_settings,
                    busy: local
                        .entry
                        .program
                        .as_deref()
                        .is_some_and(crate::agents::is_agent_name)
                        && restart::busy(&local.entry),
                }
            })
            .collect();
        self.restore.save(live);
        if !self.restore.ready_for_update() {
            self.postpone_restart();
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn restore_saved(&mut self) {
        let saved = self.restore.take();
        if !saved.is_empty() {
            tracing::info!(
                terminals = saved.len(),
                "the terminals of the last host come back"
            );
        }
        for saved in saved {
            let command = Command::CreateSession {
                request_id: Uuid::now_v7().to_string(),
                name: saved.name.clone(),
                working_dir: restore::nearest_folder(saved.folder.as_deref()),
                project_id: None,
                resume: None,
                branch: None,
                worktrees: None,
                command: saved.line.clone(),
                agent: None,
                prompt: None,
                like: None,
                size: None,
            };
            match self.begin_creation(
                command,
                None,
                Some(self.restore.screen_file(saved.id)),
                saved.quiet_settings.clone(),
                Some(saved.files.unwrap_or(saved.id)),
                saved.chat,
            ) {
                Ok(id) => {
                    self.restore.starting.insert(id, saved);
                }
                Err(error) => {
                    self.restore.forget_screen(saved.id);
                    tracing::warn!(%error, name = %saved.name, "a terminal did not come back");
                }
            }
        }
    }

    #[cfg(feature = "host")]
    fn note_mentions(&mut self, content: &Value) {
        let Some(id) = content["projectId"].as_str() else {
            return;
        };
        let Ok(project) = Uuid::parse_str(id) else {
            return;
        };
        let messages = content["messages"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let deleted = messages
            .iter()
            .chain(content["replacements"].as_array().into_iter().flatten())
            .filter(|message| message["deleted"] == true)
            .filter_map(|message| message["position"].as_u64())
            .collect::<HashSet<_>>();
        self.mentions.forget_deleted(project, &deleted);
        let mut fresh = self.mentions.new_messages(id, messages);
        fresh.retain(|message| {
            message["text"]
                .as_str()
                .is_some_and(|text| text.contains('@'))
        });
        if fresh.is_empty() {
            return;
        }
        let in_project = |entry: &SessionEntry| entry.project_id.as_deref() == Some(id);
        let terminals = self
            .local
            .iter()
            .filter(|(_, local)| in_project(&local.entry))
            .map(|(terminal, local)| (Some(*terminal), local.entry.name.as_str()))
            .chain(
                self.remotes
                    .iter()
                    .filter(|(remote, entry)| !self.local.contains_key(remote) && in_project(entry))
                    .map(|(_, entry)| (None, entry.name.as_str())),
            )
            .collect::<Vec<_>>();
        let names = crate::names::MentionNames::new(terminals.iter().map(|(_, name)| *name));
        let mut kept = Vec::new();
        for message in &fresh {
            let text = message["text"].as_str().unwrap_or_default();
            let targets = names
                .find(text)
                .into_iter()
                .filter_map(|(_, index)| terminals[index].0)
                .collect::<HashSet<_>>();
            if targets.is_empty() {
                continue;
            }
            let from = message["terminalId"]
                .as_str()
                .and_then(|terminal| Uuid::parse_str(terminal).ok());
            let person = message["authorName"]
                .as_str()
                .unwrap_or("Someone")
                .to_owned();
            let sender = match message["agent"].as_str() {
                Some(agent) => relay::Sender::Agent {
                    person,
                    agent: agent.to_owned(),
                    terminal: from.and_then(|terminal| self.place(terminal)),
                },
                None => relay::Sender::Person(person),
            };
            let author = message["authorId"].as_str().unwrap_or_default();
            for terminal in targets {
                let allowed = Some(author) == self.scope.user.as_deref()
                    || self.local.get(&terminal).is_some_and(|local| {
                        local.entry.shared_with.iter().any(|user| user == author)
                    });
                if Some(terminal) != from && allowed {
                    kept.push((
                        terminal,
                        sender.clone(),
                        text.to_owned(),
                        message["position"].as_u64().unwrap_or_default(),
                        author.to_owned(),
                    ));
                }
            }
        }
        let now = tokio::time::Instant::now();
        for (terminal, from, text, position, author) in kept {
            let name = self.local[&terminal]
                .entry
                .project_name
                .clone()
                .or_else(|| self.project_name(id))
                .unwrap_or_else(|| "project".to_owned());
            let mention = relay::Mention {
                project: name,
                project_id: project,
                from,
                text,
                position,
            };
            if Some(author.as_str()) == self.scope.user.as_deref() {
                self.mentions.keep(terminal, mention);
            } else {
                self.mentions.wait_for_check(messages::Unchecked {
                    author,
                    terminal,
                    mention,
                    since: now,
                });
            }
        }
        self.check_mentions();
        self.tell_mentions();
    }

    #[cfg(feature = "host")]
    fn check_mentions(&mut self) {
        if self.mentions.unchecked.is_empty() || self.job_capacity().is_err() {
            return;
        }
        let Some((id, authors)) = self.mentions.start_check(tokio::time::Instant::now()) else {
            return;
        };
        let network = self.network.clone();
        self.spawn(async move {
            let mut answers = HashMap::new();
            if let Ok(credentials) = network.credentials() {
                for (project, author) in authors {
                    let answer = match network
                        .project_identity(&credentials, project, &author)
                        .await
                    {
                        Ok(_) => Some(true),
                        Err(error) if error.unanswered() => None,
                        Err(_) => Some(false),
                    };
                    answers.insert((project, author), answer);
                }
            }
            Completion::Mentioned { id, answers }
        });
    }

    #[cfg(feature = "host")]
    fn place(&self, id: Uuid) -> Option<relay::Place> {
        let entry = self
            .local
            .get(&id)
            .map(|local| &local.entry)
            .or_else(|| self.remotes.get(&id))?;
        Some(relay::Place {
            name: entry.name.clone(),
            folder: entry.working_dir.clone(),
        })
    }

    #[cfg(feature = "host")]
    fn tell_peers(&self, entries: &[SessionEntry]) {
        let home = kodosi_os::fs::home_dir().ok();
        let mut peers = entries
            .iter()
            .filter(|entry| !entry.hidden && entry.status == SessionStatus::Running)
            .filter_map(|entry| {
                let agent = crate::agents::Agent::named(entry.program.as_deref()?)?;
                let here = Uuid::parse_str(&entry.id).is_ok_and(|id| self.local.contains_key(&id));
                let place = if here {
                    entry
                        .working_dir
                        .as_deref()
                        .map_or_else(String::new, |folder| {
                            folder_word(Path::new(folder), home.as_deref())
                        })
                } else {
                    entry.host_name.clone().unwrap_or_default()
                };
                let shown = crate::chat::ChatPeer {
                    terminal: entry.id.clone(),
                    name: entry.name.clone(),
                    agent: agent.name().to_owned(),
                    place,
                };
                Some((!here, crate::chat::Peer::new(shown, agent)))
            })
            .collect::<Vec<_>>();
        peers.sort_by_cached_key(|(away, peer)| (*away, peer.shown.name.to_lowercase()));
        self.links
            .reach(peers.into_iter().map(|(_, peer)| peer).collect());
    }

    #[cfg(feature = "host")]
    fn sender(&self, from: Option<Uuid>, agent: Option<&str>) -> relay::Sender {
        let person = self
            .person
            .clone()
            .unwrap_or_else(|| relay::LOCAL_PERSON.to_owned());
        let agent = agent.map(str::to_owned).or_else(|| {
            let program = self.local.get(&from?)?.entry.program.as_deref()?;
            crate::agents::Agent::named(program).map(|agent| agent.label().to_owned())
        });
        match agent {
            Some(agent) => relay::Sender::Agent {
                person,
                agent,
                terminal: from.and_then(|id| self.place(id)),
            },
            None => relay::Sender::Person(person),
        }
    }

    fn project_name(&self, id: &str) -> Option<String> {
        self.cached_events
            .get("projects.snapshot")?
            .get("projects")?
            .as_array()?
            .iter()
            .find(|project| project["id"] == id)?
            .get("name")?
            .as_str()
            .map(str::to_owned)
    }

    #[cfg(feature = "host")]
    fn tell_mentions(&mut self) {
        let now = tokio::time::Instant::now();
        let ready = self
            .mentions
            .waiting
            .keys()
            .copied()
            .filter(|id| {
                !self.mentions.telling.contains_key(id)
                    && self
                        .mentions
                        .told
                        .get(id)
                        .is_none_or(|at| now.duration_since(*at) >= messages::SPACING)
                    && self.local.get(id).is_some_and(|local| {
                        local.comes_back()
                            && messages::takes_messages(
                                local.entry.program.as_deref(),
                                local.entry.program_status.as_ref(),
                            )
                    })
            })
            .collect::<Vec<_>>();
        for id in ready {
            let Some(mut waiting) = self.mentions.waiting.remove(&id) else {
                continue;
            };
            let local = &self.local[&id];
            let project = local
                .entry
                .project_id
                .as_deref()
                .and_then(|id| Uuid::parse_str(id).ok());
            waiting.retain(|mention| Some(mention.project_id) == project);
            let Some(line) = relay::mention_line(&waiting) else {
                continue;
            };
            let terminal = TerminalTarget::Local(local.terminal.clone());
            let delivery = terminal.type_line(line, true);
            self.mentions.telling.insert(id, waiting);
            self.spawn(async move {
                Completion::Told {
                    id,
                    result: delivery.await,
                }
            });
        }
    }

    #[cfg(feature = "host")]
    fn change_agent_here(&mut self, id: Uuid, change: &crate::agents::AgentSettings) -> Result<()> {
        let entry = &self.local.get(&id).ok_or(Error::NotFound)?.entry;
        let agent = entry
            .program
            .as_deref()
            .and_then(crate::agents::Agent::named)
            .ok_or_else(|| Error::Invalid(crate::agents::NO_RUNNING_AGENT.to_owned()))?;
        let lines = agent
            .live_lines(
                change,
                entry.face,
                entry
                    .program_settings
                    .as_ref()
                    .and_then(|settings| settings.permissions),
            )
            .map_err(Error::Invalid)?;
        self.agent_changes.add(id, lines);
        self.show_pending(id);
        self.type_agent_changes();
        Ok(())
    }

    #[cfg(feature = "host")]
    fn rename_here(&mut self, id: Uuid, name: &str) {
        let Some(local) = self
            .local
            .get_mut(&id)
            .filter(|local| local.entry.name != name)
        else {
            return;
        };
        name.clone_into(&mut local.entry.name);
        let Some(line) = local
            .entry
            .program
            .as_deref()
            .and_then(crate::agents::Agent::named)
            .and_then(|agent| agent.rename_line(name))
        else {
            return;
        };
        self.agent_changes
            .add(id, vec![(line, crate::agents::AgentSettings::default())]);
        self.type_agent_changes();
    }

    #[cfg(feature = "host")]
    fn show_pending(&mut self, id: Uuid) {
        let pending = self.agent_changes.pending(id);
        if let Some(local) = self.local.get_mut(&id)
            && local.entry.program_pending != pending
        {
            local.entry.program_pending.clone_from(&pending);
            drop(local.terminal.set_pending(pending));
            self.publish_catalog();
        }
    }

    #[cfg(feature = "host")]
    fn type_agent_changes(&mut self) {
        let now = tokio::time::Instant::now();
        for id in self.agent_changes.due(now) {
            let Some(local) = self.local.get(&id).filter(|local| {
                local.comes_back()
                    && changes::takes_commands(
                        local.entry.program.as_deref(),
                        local.entry.program_status.as_ref(),
                    )
            }) else {
                continue;
            };
            let agent = local
                .entry
                .program
                .as_deref()
                .and_then(crate::agents::Agent::named);
            let questions = agent.map_or(&[][..], crate::agents::Agent::screen_questions);
            let session = local.terminal.clone();
            let terminal = TerminalTarget::Local(local.terminal.clone());
            let Some(line) = self.agent_changes.take(id) else {
                continue;
            };
            let typed = agent.is_none_or(|agent| agent.types(&line.1));
            self.spawn(async move {
                let result = async {
                    if session.chat.change(line.0.clone()).await {
                        return Ok(());
                    }
                    if !typed
                        || (!questions.is_empty()
                            && crate::agents::asks(questions, &session.read(false).await?))
                    {
                        return Err(Error::Busy);
                    }
                    terminal.type_line(line.0.clone(), true).await
                }
                .await;
                Completion::AgentTyped { id, line, result }
            });
        }
    }

    #[cfg(feature = "host")]
    fn agent_typed(
        &mut self,
        id: Uuid,
        line: (String, crate::agents::AgentSettings),
        result: Result<()>,
        current: bool,
    ) {
        let done = match &result {
            Ok(()) | Err(Error::EnterHeld) => true,
            Err(error) => {
                tracing::debug!(%id, error = %error.text(), "a change of the agent waits");
                false
            }
        };
        let part = line.1.clone();
        self.agent_changes
            .typed(id, line, done, tokio::time::Instant::now());
        if !current {
            return;
        }
        self.show_pending(id);
        if result.is_ok()
            && let Some(local) = self.local.get_mut(&id)
        {
            local.changed = local.changed.changed(&part);
            local.conversation.choices_changed();
            let settings = local
                .entry
                .program_settings
                .clone()
                .unwrap_or_default()
                .changed(&part);
            local.entry.program_settings = Some(settings.clone());
            drop(local.terminal.set_settings(None, settings));
            self.publish_catalog();
        }
        self.spawn(async {
            tokio::time::sleep(changes::SPACING).await;
            Completion::AgentChangeDue
        });
    }

    #[cfg(feature = "host")]
    fn told(&mut self, id: Uuid, result: Result<()>) {
        let Some(told) = self.mentions.telling.remove(&id) else {
            return;
        };
        if told.is_empty() || !self.local.contains_key(&id) {
            return;
        }
        match result {
            Ok(()) | Err(Error::EnterHeld) => {
                self.mentions.told.insert(id, tokio::time::Instant::now());
            }
            Err(error) => {
                tracing::debug!(%id, %error, "a project message waits for the agent");
                for mention in told {
                    self.mentions.keep(id, mention);
                }
            }
        }
    }

    #[cfg(feature = "host")]
    fn apply_wanted(&mut self) {
        let Some(user) = self.scope.user.clone() else {
            return;
        };
        for (&id, local) in &mut self.local {
            if let Some(sharing) = local.wanted.take_if(|sharing| sharing.owner == user) {
                local.entry.shared_with = if sharing.project.is_some() {
                    Vec::new()
                } else {
                    sharing.people
                };
                local.set_project(id, sharing.project, &mut self.mentions);
            }
        }
    }

    fn clear_input_notice(&mut self, session: Uuid) {
        self.unsent.remove(&session);
        if let Some(entry) = self.remotes.get_mut(&session)
            && entry.message == Some(crate::network::input_not_sent())
        {
            entry.message = None;
            self.publish_catalog();
        }
    }

    fn note_unsent_input(&mut self, session: Uuid) {
        let remotes = &self.remotes;
        self.unsent.retain(|id, _| remotes.contains_key(id));
        let notice = crate::network::input_not_sent();
        let Some(entry) = self.remotes.get_mut(&session) else {
            return;
        };
        self.unsent.insert(session, self.inputs);
        if entry.message.as_ref() != Some(&notice) {
            entry.message = Some(notice);
            self.publish_catalog();
        }
    }

    fn admit_input(&self, session: Uuid, target: TerminalTarget) -> Result<TerminalTarget> {
        let remote = matches!(target, TerminalTarget::Remote(_));
        let admitted = self.job_capacity().and_then(|()| {
            if remote
                && self
                    .typing
                    .get(&session)
                    .is_some_and(|waiting| *waiting >= MAX_TYPING)
            {
                Err(Error::Busy)
            } else {
                self.reachable(session)
            }
        });
        match admitted {
            Ok(()) => Ok(target),
            Err(error) if remote => Err(unsent(error)),
            Err(error) => Err(error),
        }
    }

    fn input(
        &mut self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        bytes: Bytes,
        permit: OwnedSemaphorePermit,
        reply: Option<oneshot::Sender<Result<()>>>,
    ) {
        let result = self
            .check_incarnation(session, incarnation)
            .and_then(|()| self.target(session))
            .and_then(|target| self.admit_input(session, target));
        match result {
            Ok(target) => {
                self.inputs += 1;
                let number = self.inputs;
                let admission = match target {
                    #[cfg(feature = "host")]
                    TerminalTarget::Local(terminal) => {
                        terminal.write_input(connection, bytes).boxed()
                    }
                    TerminalTarget::Remote(terminal) => {
                        *self.typing.entry(session).or_default() += 1;
                        let written = terminal.write_input(connection, bytes);
                        async move { written.await.map_err(unsent) }.boxed()
                    }
                };
                self.spawn(async move {
                    let result = admission.await;
                    drop(permit);
                    Completion::Typed {
                        session,
                        number,
                        reply,
                        result,
                    }
                });
            }
            Err(error) => {
                if matches!(error, Error::Unsent(_)) {
                    self.note_unsent_input(session);
                }
                match reply {
                    Some(reply) => drop(reply.send(Err(error))),
                    None if matches!(
                        error,
                        Error::Stopped | Error::NotFound | Error::Unsent(_)
                    ) => {}
                    None => tracing::warn!(%error, "input did not reach its terminal"),
                }
            }
        }
    }

    fn request(&mut self, request: Request) {
        match request {
            #[cfg(feature = "talk")]
            Request::Talk(input) => self.talk_input(input),
            Request::Snapshot(reply) => {
                self.send_waiting_list();
                drop(reply.send(self.snapshot_events()));
            }
            Request::Observe { consumer, reply } => drop(reply.send(self.observation(consumer))),
            #[cfg(feature = "host")]
            Request::Scope { reply } => drop(reply.send((
                self.scope.user.clone(),
                self.scope.epoch,
                self.events.subscribe(),
            ))),
            Request::Direct {
                consumer,
                lifetime,
                origin,
                reply,
            } => self.join(consumer, &lifetime, origin, reply),
            Request::Subscribe { session, reply } => {
                let target = self
                    .job_capacity()
                    .and_then(|()| self.reachable(session))
                    .and_then(|()| self.target(session));
                match target {
                    Ok(target) => {
                        let response = target.subscribe();
                        self.spawn(async move {
                            let result = response.await;
                            Completion::Subscribed {
                                target,
                                reply,
                                result,
                            }
                        });
                    }
                    Err(error) => {
                        drop(reply.send(Err(error)));
                    }
                }
            }
            Request::Checkpoint {
                session,
                connection,
                reply,
            } => match self.job_capacity().and_then(|()| self.target(session)) {
                Ok(target) => {
                    let response = target.checkpoint(connection);
                    self.spawn(async move {
                        Completion::Checkpoint {
                            reply,
                            result: response.await,
                        }
                    });
                }
                Err(error) => {
                    drop(reply.send(Err(error)));
                }
            },
            Request::Unsubscribe {
                session,
                connection,
            } => {
                if let Ok(target) = self.target(session) {
                    target.unsubscribe(connection);
                }
            }
            Request::WatchVideo { pipe, reply } => self.watch_video(pipe, reply),
            Request::Input {
                session,
                incarnation,
                connection,
                bytes,
                permit,
                reply,
            } => self.input(session, incarnation, connection, bytes, permit, reply),
            Request::Resize {
                session,
                incarnation,
                connection,
                size,
                reply,
            } => {
                let target = self
                    .job_capacity()
                    .and_then(|()| self.check_incarnation(session, incarnation))
                    .and_then(|()| self.target(session));
                match target {
                    Ok(target) => {
                        let response = target.resize(connection, size, None, true);
                        self.spawn(async move {
                            Completion::HeadlessControl {
                                reply,
                                result: response.await,
                            }
                        });
                    }
                    Err(error) => {
                        drop(reply.send(Err(error)));
                    }
                }
            }
            Request::Command { .. }
            | Request::TerminalCommand { .. }
            | Request::Shutdown { .. } => {}
        }
    }

    fn observation(&self, consumer: Uuid) -> Result<Observation> {
        self.send_waiting_list();
        let receiver = self.events.subscribe();
        let mut events = self.snapshot_events()?;
        events.extend(self.open_questions(consumer));
        Ok((events, receiver))
    }

    fn join(
        &mut self,
        consumer: Uuid,
        lifetime: &CancellationToken,
        origin: Origin,
        reply: oneshot::Sender<mpsc::Receiver<Event>>,
    ) {
        let (sender, receiver) = mpsc::channel(DIRECT_QUEUE);
        self.direct.retain(|_, sender| !sender.is_closed());
        self.direct.insert(consumer, sender);
        drop(reply.send(receiver));
        if !lifetime.is_cancelled() {
            self.know_consumer(consumer, origin, lifetime);
            self.show_approvals(consumer);
        }
    }

    fn target(&self, id: Uuid) -> Result<TerminalTarget> {
        #[cfg(feature = "host")]
        if let Some(local) = self.local.get(&id) {
            return Ok(TerminalTarget::Local(local.terminal.clone()));
        }
        self.connections
            .get(&id)
            .filter(|terminal| !terminal.is_closed())
            .cloned()
            .map(TerminalTarget::Remote)
            .ok_or(Error::NotFound)
    }

    #[cfg(feature = "host")]
    fn hosts(&self, id: &Uuid) -> bool {
        self.local.contains_key(id)
    }

    #[cfg(not(feature = "host"))]
    const fn hosts(&self, _id: &Uuid) -> bool {
        false
    }

    #[cfg(feature = "host")]
    fn serves(&self, id: &Uuid) -> bool {
        self.hosts(id)
            || self
                .dosi_canvas
                .as_ref()
                .is_some_and(|canvas| canvas.id == *id)
    }

    #[cfg(not(feature = "host"))]
    const fn serves(&self, _id: &Uuid) -> bool {
        false
    }

    fn listed(&self, id: &Uuid) -> bool {
        self.serves(id) || self.remotes.contains_key(id)
    }

    fn canvas_target(&self, id: Uuid) -> Result<CanvasTarget> {
        #[cfg(feature = "host")]
        if let Some(canvas) = self.dosi_canvas.as_ref().filter(|canvas| canvas.id == id) {
            return Ok(CanvasTarget::Here {
                canvas: canvas.place.canvas.clone(),
                chat: None,
            });
        }
        let target = self.target(id)?;
        Ok(match target {
            #[cfg(feature = "host")]
            TerminalTarget::Local(terminal) => CanvasTarget::Here {
                canvas: terminal.canvas,
                chat: Some(terminal.chat),
            },
            TerminalTarget::Remote(terminal) => CanvasTarget::Remote(terminal),
        })
    }

    fn check_incarnation(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let expected = self
            .remotes
            .get(&id)
            .and_then(|entry| Uuid::parse_str(&entry.incarnation_id).ok());
        #[cfg(feature = "host")]
        let expected = self
            .local
            .get(&id)
            .map(|local| local.terminal.incarnation_id)
            .or(expected);
        (expected.ok_or(Error::NotFound)? == incarnation).ok_or(Error::Stale)
    }

    fn error(&self, command: &Command, error: &Error) {
        let error = match error {
            Error::Stopped => &Error::NotFound,
            error => error,
        };
        self.emit(answer(command, Err(error)));
    }

    fn result(&self, command: &Command) {
        self.emit(answer(command, Ok(())));
    }

    fn finish(&self, command: &Command) {
        self.lane.ended(command.request_id());
        if self.answers().contains_key(command.request_id()) {
            self.result(command);
        }
    }

    fn synchronize_account(&mut self) -> Result<()> {
        let identity = self.network.identity();
        let enrolled = identity.as_ref().is_some_and(|identity| identity.enrolled);
        let user = identity.map(|identity| identity.user_id);
        let generation = self.network.generation();
        if user == self.scope.user && generation == self.scope.network_generation {
            if !enrolled {
                self.speech_unapproved();
            }
            return Ok(());
        }
        #[cfg(feature = "host")]
        {
            self.services.desktop.revoke();
            self.finish_meeting(false);
            self.fail_meeting_requests(
                false,
                &Error::Stale.text().in_language(crate::text::language()),
            );
        }
        #[cfg(feature = "host")]
        if user.is_some() {
            self.terminals_owner.clone_from(&user);
        }
        self.scope = Scope {
            user,
            network_generation: generation,
            epoch: self.scope.epoch.checked_add(1).ok_or(Error::Stopped)?,
        };
        for connection in self.connections.values() {
            connection.disconnect();
        }
        self.connections.clear();
        for opening in std::mem::take(&mut self.opening).into_values() {
            opening.cancellation.cancel();
            for command in opening.commands {
                self.error(&command, &Error::Stale);
            }
        }
        self.views.clear();
        self.reconnect.clear();
        self.details.watches.clear();
        self.dosi_watch = dosi::Watch::default();
        self.speech = speech::Speech::default();
        #[cfg(feature = "talk")]
        self.talk_end(None);
        self.wakes.forget_account();
        self.listed.clear();
        self.remotes.clear();
        self.reopen_pipes();
        self.starting.clear();
        self.faces.forget_transitions();
        self.cached_events.clear();
        self.retell_dosi_canvases();
        #[cfg(feature = "host")]
        self.restart.retell();
        self.project_latest.clear();
        self.project_unread = unread::UnreadMarks::default();
        self.project_looked.clear();
        self.attention.forget_account();
        self.unread = unread::UnreadMarks::default();
        #[cfg(feature = "host")]
        self.mentions.clear();
        self.latest_auth = None;
        self.administering.clear();
        self.forget_approvals();
        #[cfg(feature = "host")]
        self.publishing.clear();
        #[cfg(feature = "host")]
        self.retiring.clear();
        self.unpublishing.clear();
        #[cfg(feature = "host")]
        for local in self.local.values_mut() {
            local.published = false;
            local.entry.shared_with.clear();
            local.entry.project_id = None;
            local.entry.project_name = None;
            local.entry.owner_user_id.clone_from(&self.scope.user);
            local.entry.host_device_id = None;
        }
        #[cfg(feature = "host")]
        if let Some(canvas) = &mut self.dosi_canvas {
            canvas.published = false;
            canvas.entry.owner_user_id.clone_from(&self.scope.user);
            canvas.entry.host_device_id = None;
        }
        #[cfg(feature = "host")]
        self.apply_wanted();
        self.emit(self.auth_event());
        self.emit(self.speech.state());
        self.publish_catalog();
        self.publish_power();
        self.dosi_account(true);
        self.notes_account();
        Ok(())
    }

    fn approved_account(&self) -> Option<(Uuid, String)> {
        let identity = self.network.identity().filter(|identity| {
            identity.enrolled && self.scope.user.as_ref() == Some(&identity.user_id)
        })?;
        Some((Uuid::parse_str(&identity.user_id).ok()?, identity.device_id))
    }

    fn network_event(&mut self, event: BackendEvent) {
        if event.event.get("requestId").is_some() {
            let ends_sign_in = matches!(
                event.event.get("type").and_then(Value::as_str),
                Some("auth.result" | "auth.error")
            ) && self.latest_auth.take().is_some();
            self.emit(event.event);
            if ends_sign_in {
                self.emit(self.auth_event());
            }
            return;
        }
        if event.generation != self.network.generation()
            || event.user_id != self.network.identity().map(|identity| identity.user_id)
        {
            return;
        }
        if self.synchronize_account().is_err() {
            return;
        }
        if event.event["type"] == "auth.required" && event.event["reason"] == "accountDeleted" {
            self.notes_orphan();
        }
        self.dosi_account(false);
        self.notes_account();
        let kind = event
            .event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let kind = kind.as_str();
        if kind == "network.sharing" {
            #[cfg(feature = "host")]
            self.sharing_changed(&event.event);
        } else if kind == "network.dosi" {
            self.dosi_nudge(&event.event);
        } else if kind == "network.notes" {
            self.notes_changed(&event.event);
        } else if kind == "network.speech" {
            self.speech_refresh();
        } else if kind == "network.terminal" {
            self.terminal_changed(&event.event);
        } else if kind == "network.hosts" {
            self.hosts_heard(&event.event["deviceIds"]);
        } else if kind == "network.presence" {
            let heard = event.event["heard"] == true;
            match serde_json::from_value::<crate::network::Elsewhere>(event.event) {
                Ok(elsewhere) if heard => {
                    self.attention.hear_elsewhere(elsewhere);
                    self.person_changed();
                }
                Ok(_) => self.attention.lose_elsewhere(),
                Err(error) => tracing::warn!(%error, "a presence notice was unreadable"),
            }
        } else if kind == "network.sessions" {
            let result = event
                .event
                .get("sessions")
                .ok_or_else(|| Error::Invalid("session catalog missing".to_owned()))
                .and_then(|value| {
                    serde_json::from_value::<Vec<RemoteSession>>(value.clone()).map_err(Error::from)
                });
            match result {
                Ok(remotes) => self.replace_remotes(remotes),
                Err(error) => tracing::warn!(%error, "remote session catalog was unreadable"),
            }
        } else {
            match kind {
                "auth.finalizing" | "auth.restoring" => {
                    self.latest_auth = Some(event.event.clone());
                }
                "auth.required" if event.event["reason"] == "accountBanned" => {
                    self.latest_auth = Some(event.event.clone());
                    self.person = None;
                }
                "auth.ready" | "auth.required" | "auth.error" => {
                    self.latest_auth = None;
                    self.person = event.event["displayName"].as_str().map(str::to_owned);
                }
                _ => {}
            }
            let event = if kind == "projects.snapshot" {
                let event = self.take_project_marks(event.event);
                self.with_unread(event)
            } else {
                event.event
            };
            if matches!(
                kind,
                "friends.snapshot"
                    | "devices.list"
                    | "devices.link.snapshot"
                    | "projects.snapshot"
                    | "system.updateRequired"
            ) {
                self.cached_events.insert(kind.to_owned(), event.clone());
            }
            let content = (kind == "project.snapshot").then(|| event["content"].clone());
            if kind == "devices.list" {
                self.devices_listed();
            }
            self.emit(event);
            if let Some(content) = content {
                #[cfg(feature = "host")]
                self.note_mentions(&content);
                self.content_changed(&content);
            }
        }
    }

    fn seen_projects(&mut self) -> Option<&mut BTreeMap<String, u64>> {
        let user = self.scope.user.clone()?;
        Some(self.project_seen.of(user))
    }

    fn with_unread(&mut self, mut snapshot: Value) -> Value {
        let latest = self.project_latest.clone();
        let seen = self.seen_projects().cloned().unwrap_or_default();
        for project in snapshot
            .get_mut("projects")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            let id = project["id"].as_str().unwrap_or_default();
            let unread = self.project_unread.contains(id)
                || latest
                    .get(id)
                    .is_some_and(|latest| *latest > seen.get(id).copied().unwrap_or_default());
            project["unread"] = json!(unread);
        }
        snapshot
    }

    fn take_project_marks(&mut self, mut snapshot: Value) -> Value {
        let mut marked = BTreeSet::new();
        for project in snapshot
            .get_mut("projects")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            if project.remove("markedUnread") == Some(json!(true))
                && let Some(id) = project.get("id").and_then(Value::as_str)
            {
                marked.insert(id.to_owned());
            }
        }
        self.project_unread.listed(marked, &BTreeSet::new());
        let marks = &self.project_unread;
        self.project_looked.retain(|id| marks.contains(id));
        snapshot
    }

    fn publish_projects(&mut self) {
        if let Some(snapshot) = self.cached_events.get("projects.snapshot").cloned() {
            let snapshot = self.with_unread(snapshot);
            self.cached_events
                .insert("projects.snapshot".to_owned(), snapshot.clone());
            self.emit(snapshot);
        }
    }

    fn content_changed(&mut self, content: &Value) {
        let Some(id) = content["projectId"].as_str().map(str::to_owned) else {
            return;
        };
        let user = self.scope.user.clone();
        let known = self.project_latest.get(&id).copied().unwrap_or_default();
        let latest = content["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|message| {
                message["deleted"] != true
                    && (message["agent"].is_string()
                        || message["authorId"].as_str() != user.as_deref())
            })
            .filter_map(|message| message["position"].as_u64())
            .max()
            .filter(|latest| *latest > known);
        if let Some(latest) = latest {
            self.project_latest.insert(id.clone(), latest);
        }
        let cleared = content["clearedPosition"].as_u64().unwrap_or_default();
        let marked = self.seen_projects().is_some_and(|seen| {
            let previous = seen.get(&id).copied();
            let mark = previous.or(latest).unwrap_or_default().max(cleared);
            if previous == Some(mark) {
                return false;
            }
            seen.insert(id, mark);
            true
        });
        if marked {
            self.project_seen.save();
        }
        if latest.is_some() || (marked && cleared > 0) {
            self.publish_projects();
        }
    }

    fn see_project(&mut self, project: &str, position: u64, looking: bool) -> Result<()> {
        self.raise_seen(project, position)?;
        if looking && self.project_unread.contains(project) {
            self.project_looked.insert(project.to_owned());
            self.take_back_projects(tokio::time::Instant::now());
        }
        Ok(())
    }

    fn raise_seen(&mut self, project: &str, position: u64) -> Result<()> {
        let seen = self
            .seen_projects()
            .ok_or_else(|| Error::Refused(text!("Sign in to use projects.")))?;
        if seen.get(project).is_some_and(|seen| *seen >= position) {
            return Ok(());
        }
        seen.insert(project.to_owned(), position);
        self.project_seen.save();
        self.publish_projects();
        Ok(())
    }

    #[cfg(feature = "host")]
    fn sharing_changed(&mut self, event: &Value) {
        let id = event
            .get("sessionId")
            .and_then(Value::as_str)
            .and_then(|id| Uuid::parse_str(id).ok());
        let incarnation = event
            .get("incarnationId")
            .and_then(Value::as_str)
            .and_then(|id| Uuid::parse_str(id).ok());
        let users = event
            .get("sharedWith")
            .cloned()
            .and_then(|users| serde_json::from_value::<Vec<String>>(users).ok());
        let project = event
            .get("projectId")
            .cloned()
            .and_then(|project| serde_json::from_value::<Option<Uuid>>(project).ok());
        let sequence = event.get("projectSequence").and_then(Value::as_u64);
        let administering = id.is_some_and(|id| self.administering.contains(&id));
        if let (Some(id), Some(incarnation), Some(users), Some(project), Some(sequence)) =
            (id, incarnation, users, project, sequence)
            && let Some(local) = self
                .local
                .get_mut(&id)
                .filter(|local| local.terminal.incarnation_id == incarnation)
        {
            local.entry.shared_with = users;
            if !administering {
                local.set_project(
                    id,
                    project.map(|project| project.to_string()),
                    &mut self.mentions,
                );
            }
            local.project_sequence = sequence;
            self.publish_catalog();
        }
    }

    fn network_reply(&mut self, reply: BackendReply) {
        for event in reply.events {
            self.network_event(BackendEvent {
                generation: reply.generation,
                user_id: reply.user_id.clone(),
                event,
            });
        }
    }

    fn replace_remotes(&mut self, remotes: Vec<RemoteSession>) {
        let remotes = self.end_orphaned_publications(remotes);
        #[cfg(feature = "host")]
        for remote in &remotes {
            if let Some(local) = self
                .local
                .get_mut(&remote.id)
                .filter(|local| local.terminal.incarnation_id == remote.incarnation_id)
                && !self.administering.contains(&remote.id)
                && !self.publishing.contains(&remote.id)
            {
                local.entry.project_name = remote.project_name.clone().filter(|_| {
                    local.entry.project_id == remote.project_id.map(|id| id.to_string())
                });
                local
                    .entry
                    .shared_with
                    .retain(|user| remote.shared_with.contains(user));
                self.rename_here(remote.id, &remote.name);
            }
        }
        let desired = remotes
            .iter()
            .map(|entry| (entry.id, entry.incarnation_id))
            .collect::<HashMap<_, _>>();
        let returned = remotes
            .iter()
            .filter(|remote| remote.online && !self.host_online(remote.id))
            .map(|remote| remote.id)
            .collect::<Vec<_>>();
        let retired = self
            .reconnect
            .iter()
            .filter(|(id, retry)| desired.get(id) != Some(&retry.incarnation))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in retired {
            self.reconnect.remove(&id);
            if self
                .opening
                .get(&id)
                .is_some_and(|opening| opening.commands.is_empty())
                && let Some(opening) = self.opening.remove(&id)
            {
                opening.cancellation.cancel();
            }
        }
        self.views
            .retain(|id, _| desired.contains_key(id) || self.opening.contains_key(id));
        self.connections.retain(|id, connection| {
            let keep =
                desired.get(id) == Some(&connection.incarnation_id) && !connection.is_closed();
            if !keep {
                connection.disconnect();
            }
            keep
        });
        let marked = remotes
            .iter()
            .filter(|remote| remote.marked_unread)
            .map(|remote| remote.id.to_string())
            .collect();
        let live = self.attention.listed(self.network.inner.link.connects());
        let looked = if live {
            self.watched()
        } else {
            BTreeSet::new()
        };
        self.unread.listed(marked, &looked);
        let remotes = remotes
            .into_iter()
            .filter(|entry| !self.serves(&entry.id))
            .collect::<Vec<_>>();
        for remote in remotes
            .iter()
            .filter(|remote| remote.online && !remote.dosi)
        {
            if self.scope.user.as_ref() == Some(&remote.owner_user_id) {
                self.attention
                    .report(&remote.id.to_string(), remote.status.as_ref(), live);
            }
        }
        self.listed = remotes
            .iter()
            .map(|entry| (entry.id, entry.clone()))
            .collect();
        self.remotes = remotes
            .into_iter()
            .map(|entry| (entry.id, self.remote_entry(entry)))
            .collect();
        for id in returned {
            self.reconnect_now(id);
        }
        self.publish_catalog();
        self.started_remotes();
    }

    fn started_remotes(&mut self) {
        let now = tokio::time::Instant::now();
        let shown = self
            .starting
            .iter()
            .filter(|(id, starting)| {
                starting.until <= now || self.listed.get(id).is_some_and(|listed| listed.online)
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in shown {
            if let Some(starting) = self.starting.remove(&id) {
                if starting.opens_chat {
                    self.faces.start_chat(&id.to_string());
                    self.publish_catalog();
                }
                self.emit(starting.answer);
            }
        }
    }

    fn terminal_changed(&mut self, event: &Value) {
        let Ok(notice) = serde_json::from_value::<TerminalNotice>(event.clone()) else {
            tracing::warn!("a terminal notice was unreadable");
            return;
        };
        let id = notice.session_id;
        let Some(listed) = self
            .listed
            .get_mut(&id)
            .filter(|listed| listed.incarnation_id == notice.incarnation_id)
        else {
            return;
        };
        let returned = notice.online && !listed.online;
        let own = self.scope.user.as_ref() == Some(&listed.owner_user_id);
        listed.online = notice.online;
        listed.status = notice.status;
        listed.hidden &= !notice.online;
        let hidden = listed.hidden;
        self.started_remotes();
        let status = self.remote_status(id, notice.online);
        let Some(entry) = self
            .remotes
            .get_mut(&id)
            .filter(|entry| entry.incarnation_id == notice.incarnation_id.to_string())
        else {
            return;
        };
        entry.status = status;
        entry.hidden = hidden;
        if !notice.online {
            entry.program_status = None;
            entry.helpers = 0;
            entry.stopped = false;
            entry.changes = None;
        }
        if !self.streams(id) {
            self.show_shared_status(id);
        }
        if returned {
            self.reconnect_now(id);
        }
        if own && notice.online {
            let live = self
                .attention
                .hears_live(self.network.inner.link.connects());
            let status = self
                .listed
                .get(&id)
                .and_then(|listed| listed.status.as_ref());
            self.attention.report(&id.to_string(), status, live);
        }
        self.publish_catalog();
    }

    fn host_online(&self, id: Uuid) -> bool {
        self.listed.get(&id).is_none_or(|remote| remote.online)
    }

    fn remote_status(&self, id: Uuid, online: bool) -> SessionStatus {
        if !online {
            SessionStatus::Offline
        } else if self.recovering(id) {
            SessionStatus::Reconnecting
        } else {
            SessionStatus::Running
        }
    }

    fn reconnect_now(&mut self, id: Uuid) {
        if let Some(retry) = self.reconnect.get_mut(&id) {
            retry.failures = 0;
            retry.next = tokio::time::Instant::now();
        }
    }

    fn listed_remote(&self, remote: &RemoteSession) -> RemoteSession {
        self.listed
            .get(&remote.id)
            .filter(|listed| listed.incarnation_id == remote.incarnation_id)
            .cloned()
            .unwrap_or_else(|| remote.clone())
    }

    fn show_shared_status(&mut self, id: Uuid) {
        let shared = self
            .listed
            .get(&id)
            .filter(|listed| listed.online)
            .map(|listed| (listed.incarnation_id.to_string(), listed.status.clone()));
        if let Some(entry) = self.remotes.get_mut(&id) {
            let status = shared
                .filter(|(incarnation, _)| *incarnation == entry.incarnation_id)
                .and_then(|(_, status)| status);
            forget_stale_title(entry, status.as_ref());
            entry.program = status.as_ref().and_then(|status| status.program.clone());
            entry.program_account = status.as_ref().and_then(|status| status.account);
            entry.program_status = status.as_ref().and_then(TerminalStatus::program_status);
            entry.helpers = status.as_ref().map_or(0, |status| status.helpers);
        }
    }

    fn end_orphaned_publications(&mut self, remotes: Vec<RemoteSession>) -> Vec<RemoteSession> {
        let Some(identity) = self.network.identity() else {
            return remotes;
        };
        let (orphaned, remotes): (Vec<_>, Vec<_>) = remotes.into_iter().partition(|remote| {
            remote.host_device_id == identity.device_id && !self.serves(&remote.id)
        });
        for remote in orphaned {
            if remote.owner_user_id != identity.user_id
                || self.unpublishing.contains(&remote.id)
                || self.job_capacity().is_err()
            {
                continue;
            }
            self.unpublishing.insert(remote.id);
            let network = self.network.clone();
            let generation = self.scope.network_generation;
            self.spawn(async move {
                let result = if network.generation() == generation {
                    network
                        .end_hosted(remote.id, remote.incarnation_id)
                        .await
                        .map_err(Error::from)
                } else {
                    Err(Error::Stale)
                };
                Completion::Unpublished {
                    id: remote.id,
                    result,
                }
            });
        }
        remotes
    }

    pub(crate) fn recovering(&self, id: Uuid) -> bool {
        let resuming = self.opening.contains_key(&id)
            && self
                .connections
                .get(&id)
                .is_some_and(RemoteTerminal::is_paused);
        self.shown(id) && self.keeps_screen(id) && !resuming
    }

    fn streams(&self, id: Uuid) -> bool {
        self.connections
            .get(&id)
            .is_some_and(|connection| !connection.is_closed() && !connection.is_interrupted())
    }

    fn stalls(&self, id: Uuid) -> bool {
        self.streams(id)
            && self
                .connections
                .get(&id)
                .is_some_and(RemoteTerminal::is_stalled)
    }

    fn goes_direct(&self, id: Uuid) -> bool {
        self.streams(id)
            && self
                .connections
                .get(&id)
                .is_some_and(RemoteTerminal::is_direct)
    }

    fn keeps_screen(&self, id: Uuid) -> bool {
        self.connections
            .get(&id)
            .is_some_and(|connection| connection.is_interrupted() && !connection.is_closed())
    }

    fn holds_view(&self, id: Uuid) -> bool {
        self.connections
            .get(&id)
            .is_some_and(|connection| !connection.is_closed())
    }

    fn remote_entry(&self, remote: RemoteSession) -> SessionEntry {
        let is_owner = self.scope.user.as_deref() == Some(remote.owner_user_id.as_str());
        let connection_state = if self.holds_view(remote.id) {
            ConnectionState::Connected
        } else if self.opening.contains_key(&remote.id) {
            ConnectionState::Connecting
        } else {
            ConnectionState::Offline
        };
        let previous = self
            .remotes
            .get(&remote.id)
            .filter(|entry| entry.incarnation_id == remote.incarnation_id.to_string());
        let live = connection_state == ConnectionState::Connected;
        let streaming = self.streams(remote.id);
        let shared = remote.status.as_ref().filter(|_| remote.online);
        let program = if streaming {
            previous.and_then(|entry| entry.program.clone())
        } else {
            shared.and_then(|status| status.program.clone())
        };
        let face = previous.filter(|_| live).and_then(|entry| entry.face);
        let settings = previous
            .filter(|_| streaming)
            .and_then(|entry| entry.program_settings.clone());
        let mut entry = SessionEntry {
            attention: false,
            unread: false,
            connected_users: if streaming {
                previous.map_or_else(Vec::new, |entry| entry.connected_users.clone())
            } else {
                vec![]
            },
            program_live: crate::agents::live_of(program.as_deref(), face, settings.as_ref()),
            program_settings: settings,
            program_pending: previous
                .filter(|_| streaming)
                .and_then(|entry| entry.program_pending.clone()),
            program,
            program_account: if streaming {
                previous.and_then(|entry| entry.program_account)
            } else {
                shared.and_then(|status| status.account)
            },
            program_outside: false,
            program_note: None,
            prompt: false,
            repository: false,
            title: previous.and_then(|entry| entry.title.clone()),
            title_program: previous.and_then(|entry| entry.title_program.clone()),
            program_status: if streaming {
                previous
                    .filter(|_| remote.online)
                    .and_then(|entry| entry.program_status.clone())
            } else {
                shared.and_then(TerminalStatus::program_status)
            },
            working: false,
            waiting: None,
            activity: None,
            context: previous
                .filter(|_| live)
                .and_then(|entry| entry.context.clone()),
            canvas: previous
                .filter(|_| live)
                .and_then(|entry| entry.canvas.clone()),
            face,
            shown_face: crate::terminal::TerminalFace::Terminal,
            starting_chat: false,
            helpers: previous
                .filter(|_| remote.online)
                .map_or(0, |entry| entry.helpers),
            look: previous.map_or_default(|entry| entry.look),
            id: remote.id.to_string(),
            incarnation_id: remote.incarnation_id.to_string(),
            kind: SessionKind::Remote,
            name: remote.name,
            working_dir: previous.and_then(|entry| entry.working_dir.clone()),
            repository_dir: previous.and_then(|entry| entry.repository_dir.clone()),
            owner_user_id: Some(remote.owner_user_id),
            owner_name: Some(remote.owner_name),
            host_device_id: Some(remote.host_device_id),
            host_name: Some(remote.host_name),
            is_owner,
            status: self.remote_status(remote.id, remote.online),
            connection_state,
            stalled: self.stalls(remote.id),
            direct: self.goes_direct(remote.id),
            shows_screen: previous
                .filter(|_| live)
                .is_some_and(|entry| entry.shows_screen),
            hidden: remote.hidden && !remote.online,
            message: self
                .remotes
                .get(&remote.id)
                .and_then(|entry| entry.message.clone()),
            project_id: remote.project_id.map(|id| id.to_string()),
            project_name: remote.project_name,
            shared_with: remote.shared_with,
            restored_from: remote.restored_from.map(|id| id.to_string()),
            stopped: previous.filter(|_| live).is_some_and(|entry| entry.stopped),
            changes: previous.filter(|_| live).and_then(|entry| entry.changes),
            dosi: remote.dosi,
        };
        if !streaming {
            forget_stale_title(&mut entry, shared);
            entry.helpers = shared.map_or(0, |status| status.helpers);
        }
        entry
    }

    #[cfg(feature = "host")]
    fn ended(&mut self, id: Uuid) {
        self.mentions.forget(id);
        self.agent_changes.forget(id);
        if let Some(worktree) = self
            .local
            .get(&id)
            .and_then(|local| local.worktree.as_ref())
        {
            self.forget_diff(worktree);
        }
        self.launcher.release_quiet(id);
        let (published, worktree) = self.local.remove(&id).map_or((false, None), |local| {
            let canvas = local.terminal.canvas.clone();
            let files = local.files.1;
            tokio::spawn(async move {
                canvas.end(true).await;
                remove_session_files(files).await;
            });
            (local.published, local.worktree)
        });
        if published || self.publishing.contains(&id) {
            self.retiring.insert(id);
        }
        if let Some(worktree) = worktree {
            let inside = |directory: &Option<String>| {
                directory
                    .as_deref()
                    .is_some_and(|directory| Path::new(directory).starts_with(&worktree.path))
            };
            let starting = self.creating.values().any(|command| {
                matches!(command, Command::CreateSession { working_dir, .. } if inside(working_dir))
            });
            if !starting
                && !self
                    .local
                    .values()
                    .any(|other| inside(&other.entry.working_dir))
            {
                tokio::spawn(crate::worktree::remove_unchanged(worktree));
            }
        }
        self.publish_catalog();
        self.retire_publications();
    }

    fn change(&mut self, change: SessionChange) {
        match change {
            SessionChange::RemoteEnded { id, instance_id } => {
                if self
                    .connections
                    .get(&id)
                    .is_some_and(|connection| connection.instance_id == instance_id)
                {
                    self.connections.remove(&id);
                    self.views.remove(&id);
                    self.reconnect.remove(&id);
                    self.remotes.remove(&id);
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Presence { id, users } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.connected_users = users;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Cwd {
                id,
                path,
                repository_dir,
            } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.repository = repository_dir.is_some();
                    local.entry.repository_dir =
                        repository_dir.map(|folder| folder.to_string_lossy().into_owned());
                    local.entry.working_dir = Some(path.to_string_lossy().into_owned());
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Program { id, program } => {
                if let Some(local) = self.local.get_mut(&id) {
                    let copilot = Some(crate::agents::Agent::Copilot.name());
                    let ended_quiet = (local.entry.program.as_deref() == copilot
                        && program.as_deref() != copilot)
                        .then(|| self.launcher.quiet_settings_of(id))
                        .flatten();
                    local.conversation.program_changed(
                        program.is_none(),
                        tokio::time::Instant::now(),
                        ended_quiet.clone(),
                    );
                    if ended_quiet.is_some() {
                        self.launcher.release_quiet(id);
                    }
                    local.entry.program.clone_from(&program);
                    local.terminal.chat.forget_app_plan();
                    local.entry.program_account = None;
                    local.account_folder = None;
                    local.terminal.canvas.desktop.copilot(&self.launcher, None);
                    local.entry.program_outside = false;
                    local.entry.program_note = None;
                    local.entry.program_settings = None;
                    local.entry.program_live =
                        crate::agents::live_of(program.as_deref(), local.entry.face, None);
                    local.entry.program_pending = None;
                    local.changed = crate::agents::AgentSettings::default();
                    self.agent_changes.forget(id);
                    self.publish_catalog();
                    self.find_account(id, program.as_deref());
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Account { id, account } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.program_account = account;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Settings { id, settings } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.program_live = crate::agents::live_of(
                        local.entry.program.as_deref(),
                        local.entry.face,
                        Some(&settings),
                    );
                    local.entry.program_settings = Some(settings);
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::AgentChange { id, change } => {
                if let Err(error) = self.change_agent_here(id, &change) {
                    tracing::debug!(%id, error = %error.text(), "a change of the agent stays undone");
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Prompt { id, prompt } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.prompt = prompt;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::LineEnded { id } => {
                let copilot = Some(crate::agents::Agent::Copilot.name());
                if self
                    .local
                    .get(&id)
                    .is_some_and(|local| local.entry.program.as_deref() != copilot)
                {
                    self.launcher.release_quiet(id);
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Title { id, title } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.title = title;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Bell { id } => {
                self.emit(json!({"type":"term.bell", "sessionId":id}));
                let key = id.to_string();
                if self.local.get(&id).is_some_and(|local| calls(&local.entry))
                    && !self.attention.signed(&key)
                    && !self.watched().contains(&key)
                {
                    self.attention.mark_here(&key);
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Seen { id } => {
                if self.attention.seen_elsewhere(&id.to_string()) {
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Status { id, status } => {
                if let Some(local) = self.local.get_mut(&id) {
                    let working = |status: Option<&crate::terminal::ProgramStatus>| {
                        status.is_some_and(|status| {
                            status.state == crate::terminal::ProgramState::Working
                        })
                    };
                    let ended_turn =
                        working(local.entry.program_status.as_ref()) && !working(status.as_ref());
                    local.entry.program_status = status;
                    self.publish_catalog();
                    self.tell_mentions();
                    self.type_agent_changes();
                    self.continue_restored();
                    if ended_turn {
                        self.count_branch(id);
                    }
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Context { id, context } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.context = context;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Canvas { id } => self.sync_canvas(&id.to_string()),
            #[cfg(feature = "host")]
            SessionChange::Stopped { id, stopped } => {
                if let Some(local) = self.local.get_mut(&id)
                    && local.entry.stopped != stopped
                {
                    local.entry.stopped = stopped;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::ShowChanges { id } => self.show_changes_here(id),
            #[cfg(feature = "host")]
            SessionChange::Chat {
                id,
                face,
                helpers,
                runs,
            } => {
                let Some(local) = self.local.get_mut(&id) else {
                    return;
                };
                let shown = (local.entry.face, local.entry.helpers) != (face, helpers);
                if shown {
                    local.entry.face = face;
                    local.entry.helpers = helpers;
                    local.entry.program_live = crate::agents::live_of(
                        local.entry.program.as_deref(),
                        face,
                        local.entry.program_settings.as_ref(),
                    );
                    if face.is_some() {
                        local.entry.program_note = None;
                    }
                }
                let ran = if local.runs == runs {
                    false
                } else {
                    local.runs = runs;
                    local.take_runs()
                };
                if shown || ran {
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Notification { id, title, body } => {
                let key = id.to_string();
                if let Some(incarnation) = self
                    .local
                    .get(&id)
                    .map(|local| local.terminal.incarnation_id)
                    && !self.attention.marked(&key)
                    && !self.watched().contains(&key)
                {
                    self.attention.mark_here(&key);
                    self.publish_catalog();
                    if let Some(cue) = self.attention.notification_cue(tokio::time::Instant::now())
                    {
                        self.emit(json!({"type":"term.notification", "sessionId":id,
                            "runtimeIncarnationId":incarnation, "title":title, "body":body,
                            "cue":cue}));
                    }
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Ended { id, reason } => {
                self.ended(id);
                tracing::info!(%id, %reason, "session ended");
            }
            SessionChange::Metadata {
                id,
                incarnation,
                instance_id,
                metadata,
            } => {
                if self.connections.get(&id).is_some_and(|connection| {
                    connection.incarnation_id == incarnation
                        && connection.instance_id == instance_id
                }) && let Some(entry) = self.remotes.get_mut(&id)
                {
                    entry.connected_users = metadata.connected_users;
                    entry.working_dir = metadata.directory;
                    entry.repository_dir = metadata.repository_dir;
                    entry.title = metadata.title;
                    entry.title_program.clone_from(&metadata.program);
                    entry.program_live = crate::agents::live_of(
                        metadata.program.as_deref(),
                        metadata.face,
                        metadata.settings.as_deref(),
                    );
                    entry.program = metadata.program;
                    entry.program_account = metadata.account;
                    entry.program_settings = metadata.settings.map(|settings| *settings);
                    entry.program_pending = metadata.pending.map(|pending| *pending);
                    entry.program_status = metadata.status;
                    entry.context = metadata.context;
                    let owner = entry.is_owner;
                    entry.shows_screen = owner && metadata.screen_available;
                    entry.canvas = metadata.canvas.map(|canvas| crate::canvas::Canvas {
                        screen: canvas.screen.filter(|_| owner),
                        desktop_revision: canvas.desktop_revision.filter(|_| owner),
                        ..*canvas
                    });
                    entry.face = metadata.face;
                    entry.helpers = metadata.helpers;
                    entry.look = metadata.look;
                    entry.stopped = metadata.stopped;
                    entry.changes = metadata.changes;
                    self.publish_catalog();
                }
            }
            SessionChange::RemoteInterrupted {
                id,
                incarnation,
                instance_id,
                reason,
            } => self.remote_lost(id, incarnation, instance_id, reason, true),
            SessionChange::RemotePaused {
                id,
                incarnation,
                instance_id,
            } => self.remote_paused(id, incarnation, instance_id),
            SessionChange::RemoteResumed => {}
            SessionChange::PipeEnded {
                pipe,
                attempt,
                carried,
            } => self.document_ended(pipe, attempt, carried),
            SessionChange::ChatSent { pipe, id, refusal } => {
                self.message_answered(pipe, &id, refusal);
            }
            SessionChange::ChatPicture {
                pipe,
                attempt,
                part,
            } => self.picture_arrived(pipe, attempt, part),
            SessionChange::RemoteRoute {
                id,
                incarnation,
                instance_id,
            } => {
                let route = (self.stalls(id), self.goes_direct(id));
                if self.current(id, incarnation, instance_id)
                    && let Some(entry) = self
                        .remotes
                        .get_mut(&id)
                        .filter(|entry| (entry.stalled, entry.direct) != route)
                {
                    (entry.stalled, entry.direct) = route;
                    self.publish_catalog();
                }
            }
            SessionChange::RemoteWanted {
                id,
                incarnation,
                instance_id,
            } => {
                if self.current(id, incarnation, instance_id) && self.due(id) {
                    self.connect(id);
                }
            }
            SessionChange::RemoteClosed {
                id,
                incarnation,
                instance_id,
                reason,
            } => self.remote_lost(id, incarnation, instance_id, reason, false),
            SessionChange::File {
                id,
                incarnation,
                instance_id,
                name,
                state,
                sent,
                total,
                message,
            } => {
                if self.connections.get(&id).is_some_and(|connection| {
                    connection.incarnation_id == incarnation
                        && connection.instance_id == instance_id
                }) {
                    self.emit(json!({"type":"session.file", "sessionId":id, "name":name,
                        "state":state, "sent":sent, "total":total, "message":message}));
                }
            }
        }
    }

    fn remote_lost(
        &mut self,
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
        reason: crate::text::Text,
        interrupted: bool,
    ) {
        if !self.current(id, incarnation, instance_id) {
            return;
        }
        tracing::warn!(%id, %reason, interrupted, "remote terminal connection lost");
        if interrupted && self.views.contains_key(&id) {
            let previous = self.reconnect.get(&id);
            let stable = previous
                .and_then(|retry| retry.connected)
                .is_some_and(|at| at.elapsed() >= crate::network::STABLE_CONNECTION);
            let failures = if stable {
                0
            } else {
                previous.map_or(0, |retry| retry.failures.saturating_add(1))
            };
            self.reconnect.insert(
                id,
                Reconnect {
                    incarnation,
                    failures,
                    next: tokio::time::Instant::now() + Reconnect::delay(failures),
                    connected: None,
                    failure: crate::diagnostics::Repeats::new(),
                },
            );
        } else if let Some(connection) = self.connections.remove(&id) {
            connection.disconnect();
        }
        let kept = self.views.contains_key(&id) && self.keeps_screen(id);
        let online = self.host_online(id);
        let status = self.remote_status(id, online);
        if let Some(entry) = self.remotes.get_mut(&id) {
            entry.connected_users.clear();
            entry.direct = false;
            if kept {
                entry.status = status;
                let lost = crate::network::input_not_sent();
                entry.message = reason.words().ends_with(lost.words()).then_some(lost);
                if entry.message.is_some() {
                    self.unsent.insert(id, self.inputs);
                }
            } else {
                entry.connection_state = ConnectionState::Offline;
                entry.message = online.then_some(reason);
            }
        }
        if !kept {
            self.show_shared_status(id);
        }
        self.publish_catalog();
    }

    fn remote_paused(&mut self, id: Uuid, incarnation: Uuid, instance_id: Uuid) {
        if !self.current(id, incarnation, instance_id) {
            return;
        }
        if let Some(entry) = self.remotes.get_mut(&id) {
            entry.connected_users.clear();
        }
        self.show_shared_status(id);
        self.publish_catalog();
        if self.shown(id) && self.due(id) {
            self.connect(id);
        }
    }

    fn retry_views_now(&mut self) {
        let now = tokio::time::Instant::now();
        for retry in self.reconnect.values_mut() {
            retry.failures = 0;
            retry.next = now;
        }
    }

    fn reconnect_views(&mut self) {
        let connects = self.network.inner.link.connects();
        if connects != self.link_connects {
            self.link_connects = connects;
            let waiting = self
                .reconnect
                .keys()
                .copied()
                .filter(|id| self.shown(*id))
                .collect::<Vec<_>>();
            for id in waiting {
                self.reconnect_now(id);
            }
        }
        let now = tokio::time::Instant::now();
        let ids = self
            .waiting_views()
            .filter(|(_, next)| *next <= now)
            .map(|(id, _)| id)
            .take(4)
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            self.next_reconnects = now + RECONNECT_PACE;
        }
        for id in ids {
            self.connect(id);
        }
    }

    fn waiting_views(&self) -> impl Iterator<Item = (Uuid, tokio::time::Instant)> {
        self.reconnect
            .iter()
            .filter(|(id, _)| {
                self.shown(**id)
                    && self.host_online(**id)
                    && self
                        .connections
                        .get(id)
                        .is_none_or(RemoteTerminal::is_interrupted)
                    && !self.opening.contains_key(id)
                    && !self.network.inner.link.in_background()
            })
            .map(|(id, retry)| (*id, retry.next))
    }

    #[cfg(feature = "host")]
    fn publish_locals(&mut self) {
        let Some(identity) = self.network.identity() else {
            return;
        };
        if !identity.enrolled {
            return;
        }
        let published = self.local.values().filter(|local| local.published).count();
        let available = MAX_PUBLICATIONS_IN_FLIGHT
            .saturating_sub(self.publishing.len())
            .min(MAX_JOBS.saturating_sub(self.jobs.len()))
            .min(
                MAX_SESSIONS
                    .saturating_sub(published + self.publishing.len() + self.retiring.len()),
            );
        let ids = self
            .local
            .iter()
            .filter(|(id, local)| {
                !local.published && !local.terminal.is_closed() && !self.publishing.contains(id)
            })
            .take(available)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ids {
            self.publish(id, self.local[&id].publication(id));
        }
        let waiting = self
            .dosi_canvas
            .as_ref()
            .filter(|canvas| !canvas.published && !self.publishing.contains(&canvas.id))
            .filter(|_| self.jobs.len() < MAX_JOBS)
            .map(|canvas| (canvas.id, canvas.publication()));
        if let Some((id, publication)) = waiting {
            self.publish(id, publication);
        }
    }

    #[cfg(feature = "host")]
    fn publish(
        &mut self,
        id: Uuid,
        (info, host_requests, output, attention): (
            LocalPublication,
            mpsc::Sender<crate::network::HostRequest>,
            broadcast::Receiver<crate::network::PublishedFrame>,
            crate::network::PublishedMark,
        ),
    ) {
        let network = self.network.clone();
        let generation = self.scope.network_generation;
        self.publishing.insert(id);
        self.spawn(async move {
            let incarnation = info.incarnation_id;
            let result = if network.generation() == generation {
                network
                    .publish(info, host_requests, output, attention)
                    .await
            } else {
                Err(crate::network::Error::Stale)
            };
            Completion::Published {
                id,
                incarnation,
                refused: matches!(
                    result,
                    Err(crate::network::Error::Backend {
                        status: 403 | 404,
                        ..
                    })
                ),
                result: result.map_err(Error::from),
            }
        });
    }

    #[cfg(feature = "host")]
    fn retire_publications(&mut self) {
        let available = MAX_JOBS.saturating_sub(self.jobs.len());
        let ids = self
            .retiring
            .iter()
            .filter(|id| !self.unpublishing.contains(id))
            .take(available)
            .copied()
            .collect::<Vec<_>>();
        for id in ids {
            let network = self.network.clone();
            let generation = self.scope.network_generation;
            self.unpublishing.insert(id);
            self.spawn(async move {
                let result = if network.generation() == generation {
                    network.unpublish(id).await.map_err(Error::from)
                } else {
                    Err(Error::Stale)
                };
                Completion::Unpublished { id, result }
            });
        }
    }
}

#[cfg(feature = "host")]
fn canvas_folder(files: &Path) -> PathBuf {
    files.with_extension("canvas")
}

#[cfg(feature = "host")]
async fn remove_session_files(files: PathBuf) {
    remove_files(canvas_folder(&files)).await;
    remove_files(files).await;
}

#[cfg(feature = "host")]
async fn keep_files(data_root: &Path, returning: HashSet<Uuid>) {
    let root = crate::terminal::files_root(data_root);
    drop(
        tokio::task::spawn_blocking(move || {
            for folder in std::fs::read_dir(root).into_iter().flatten().flatten() {
                let kept = folder
                    .file_name()
                    .to_str()
                    .and_then(|name| {
                        Uuid::parse_str(name.strip_suffix(".canvas").unwrap_or(name)).ok()
                    })
                    .is_some_and(|id| returning.contains(&id));
                if !kept {
                    drop(std::fs::remove_dir_all(folder.path()));
                }
            }
        })
        .await,
    );
}

#[cfg(feature = "host")]
async fn remove_files(folder: PathBuf) {
    drop(tokio::task::spawn_blocking(move || std::fs::remove_dir_all(folder)).await);
}
