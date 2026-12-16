use std::{path::PathBuf, time::Duration};

use bytes::Bytes;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::text::Text;

mod backend_client;
pub(crate) mod crypto;
#[cfg(test)]
pub(crate) mod fake_backend;
mod http;
mod terminal_connections;
mod wire;

#[cfg(test)]
mod tests;

pub(crate) use backend_client::BackendClient;
#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) use backend_client::device_label;
pub(crate) use backend_client::host_label;
pub(crate) use backend_client::{
    DELETION_LIFE, Marked, NoteWrite, NotesPage, ProjectMember, SIGN_IN_LIFE, SignIn, shareable,
};
#[cfg(feature = "host")]
pub(crate) use terminal_connections::Answering;

#[derive(Debug)]
pub enum Error {
    Invalid {
        reason: String,
    },
    Text(Text),
    Trust(Text),
    NotAllowed(Text),
    SignedOut,
    AccountDeleted,
    AccountBanned,
    EnrollmentRequired,
    Stale,
    Busy,
    Closed,
    Io(std::io::Error),
    Http(reqwest::Error),
    Dns,
    Unreachable,
    Timeout,
    Dropped,
    Json(serde_json::Error),
    Backend {
        status: u16,
        message: Text,
        limit: Option<String>,
    },
    UpdateRequired,
    ServerOutdated,
    ChannelVersion {
        peer_newer: bool,
    },
}

impl Error {
    pub fn text(&self) -> Text {
        match self {
            Self::Invalid { reason } => Text::plain(reason.clone()),
            Self::Text(text)
            | Self::Trust(text)
            | Self::NotAllowed(text)
            | Self::Backend { message: text, .. } => text.clone(),
            Self::SignedOut => text!("Sign in to continue."),
            Self::AccountDeleted => text!("This Kodosi account was deleted."),
            Self::AccountBanned => text!(
                "This account is banned because it tried too many user names. Ask the operator of this Kodosi server to remove the ban."
            ),
            Self::EnrollmentRequired => {
                text!("This device is not approved for your account. Approve it first.")
            }
            Self::Stale => Text::plain("This request belongs to an earlier account connection."),
            Self::Busy => text!("The connection is busy. Try again."),
            Self::Closed => Text::plain("The connection has closed."),
            Self::Io(error) => Text::plain(error.to_string()),
            Self::Http(error) => Text::plain(error.to_string()),
            Self::Json(error) => Text::plain(error.to_string()),
            Self::Dns => text!(
                "Kodosi could not find the server address. Check your connection and try again."
            ),
            Self::Unreachable => {
                text!("Kodosi cannot reach the server. Check your connection and try again.")
            }
            Self::Timeout => text!(
                "The server did not respond in time, so Kodosi cannot tell if the operation worked."
            ),
            Self::Dropped => text!(
                "The connection to the server dropped, so Kodosi cannot tell if the operation worked."
            ),
            Self::UpdateRequired => {
                text!("This version of Kodosi is too old for the server. Update Kodosi.")
            }
            Self::ServerOutdated => {
                text!("The server uses an older version of Kodosi. Its operator must update it.")
            }
            Self::ChannelVersion { peer_newer: true } => text!(
                "The other computer has a newer version of Kodosi. Update Kodosi to open this session."
            ),
            Self::ChannelVersion { peer_newer: false } => {
                text!("The other computer has an older version of Kodosi. Update Kodosi there.")
            }
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.text().fmt(formatter)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Http(error) => Some(error),
            Self::Json(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<Text> for Error {
    fn from(text: Text) -> Self {
        Self::Text(text)
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        if error.is_dns() {
            Self::Dns
        } else if error.is_connect() {
            Self::Unreachable
        } else if error.is_timeout() {
            Self::Timeout
        } else if error.is_request() || error.is_body() {
            Self::Dropped
        } else {
            Self::Http(error)
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn user_facing(&self) -> bool {
        !matches!(self, Self::Stale | Self::Closed)
    }

    pub(crate) fn unanswered(&self) -> bool {
        matches!(
            self,
            Self::Io(_)
                | Self::Http(_)
                | Self::Dns
                | Self::Unreachable
                | Self::Timeout
                | Self::Dropped
                | Self::Busy
        ) || matches!(self, Self::Backend { status, .. } if *status == 429 || *status >= 500)
    }

    pub(crate) fn dosi_quota(&self) -> bool {
        matches!(self, Self::Backend { status: 403, limit: Some(limit), .. }
            if matches!(limit.as_str(), "dosi-message" | "project-data"))
    }

    pub(crate) fn never_taken(&self) -> bool {
        matches!(
            self,
            Self::Backend {
                status: 400 | 413,
                ..
            }
        ) || self.dosi_quota()
    }
}

pub(crate) fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid {
        reason: reason.into(),
    }
}

fn unconfirmed() -> Error {
    Error::Text(text!(
        "The connection closed before the session's computer confirmed the operation, and Kodosi did not send it again."
    ))
}

pub(crate) fn untrusted(reason: impl Into<std::borrow::Cow<'static, str>>) -> Error {
    Error::Trust(Text::plain(reason))
}

pub(crate) fn stagger(delay: Duration) -> Duration {
    let mut random = [0; 4];
    if aws_lc_rs::rand::fill(&mut random).is_err() {
        return delay;
    }
    delay.mul_f64(0.5 + f64::from(u32::from_le_bytes(random)) / f64::from(u32::MAX) / 2.0)
}

pub(crate) struct Backoff {
    delay: Duration,
}

impl Backoff {
    #[cfg(not(test))]
    const FIRST: Duration = Duration::from_secs(2);
    #[cfg(test)]
    const FIRST: Duration = Duration::from_millis(20);
    #[cfg(not(test))]
    const LONGEST: Duration = Duration::from_mins(1);
    #[cfg(test)]
    const LONGEST: Duration = Duration::from_millis(200);

    pub(crate) const fn new() -> Self {
        Self { delay: Self::FIRST }
    }

    pub(crate) fn wait(&mut self) -> Duration {
        let delay = self.delay;
        self.delay = (self.delay * 2).min(Self::LONGEST);
        stagger(delay)
    }

    pub(crate) const fn worked(&mut self) {
        self.delay = Self::FIRST;
    }
}

const SHORTEST_SLEEP: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
pub(crate) struct Moment {
    pub(crate) monotonic: tokio::time::Instant,
    pub(crate) wall: std::time::SystemTime,
}

impl Moment {
    pub(crate) fn now() -> Self {
        Self {
            monotonic: tokio::time::Instant::now(),
            wall: std::time::SystemTime::now(),
        }
    }

    pub(crate) fn slept_until(self, later: Self) -> bool {
        let awake = later.monotonic.saturating_duration_since(self.monotonic);
        let passed = later.wall.duration_since(self.wall).unwrap_or_default();
        passed > awake + SHORTEST_SLEEP
    }

    /// On Windows the monotonic clock also counts the time of a sleep.
    #[cfg(feature = "host")]
    pub(crate) fn slept_through(self, later: Self) -> bool {
        later.wall.duration_since(self.wall).unwrap_or_default() > SHORTEST_SLEEP
    }
}

#[derive(Clone)]
pub(crate) struct BackendConfig {
    pub api_url: Url,
    pub issuer: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    pub data_root: PathBuf,
    pub secret_service: String,
    pub isolated: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Identity {
    pub user_id: String,
    pub device_id: String,
    pub display_name: String,
    pub enrolled: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct BackendEvent {
    pub generation: u64,
    pub user_id: Option<String>,
    pub event: Value,
}

#[derive(Debug)]
pub(crate) struct BackendReply {
    pub generation: u64,
    pub user_id: Option<String>,
    pub events: Vec<Value>,
    pub answered_later: bool,
}

#[cfg(feature = "host")]
#[derive(Debug, Clone)]
pub(crate) struct LocalPublication {
    pub session_id: Uuid,
    pub incarnation_id: Uuid,
    pub name: String,
    pub project_id: Option<Uuid>,
    pub project_sequence: u64,
    pub shared_with: std::collections::BTreeSet<String>,
    pub restored_from: Option<Uuid>,
    pub dosi: bool,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "the server's facts of a session"
)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteSession {
    pub id: Uuid,
    pub incarnation_id: Uuid,
    pub name: String,
    pub owner_user_id: String,
    pub owner_name: String,
    pub host_device_id: String,
    pub host_name: String,
    pub project_id: Option<Uuid>,
    pub project_name: Option<String>,
    pub shared_with: Vec<String>,
    pub online: bool,
    pub status: Option<TerminalStatus>,
    pub hidden: bool,
    pub restored_from: Option<Uuid>,
    pub marked_unread: bool,
    pub dosi: bool,
}

/// The relay server reads this metadata, so it carries no terminal or program text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TerminalStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<crate::terminal::ProgramState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::terminal::BlockedKind>,
    #[serde(default, skip_serializing_if = "crate::terminal::no_helpers")]
    pub helpers: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attention: bool,
}

impl TerminalStatus {
    #[cfg(feature = "host")]
    pub(crate) fn of(metadata: &crate::terminal::TerminalMetadata) -> Self {
        Self {
            program: metadata.program.clone(),
            account: metadata.account.filter(|_| metadata.program.is_some()),
            state: metadata.status.as_ref().map(|status| status.state),
            kind: metadata.status.as_ref().and_then(|status| status.kind),
            helpers: if metadata.program.is_some() {
                metadata.helpers
            } else {
                0
            },
            attention: false,
        }
    }

    #[cfg(feature = "host")]
    pub(crate) fn marked(mut self, marked: Option<crate::terminal::Waiting>) -> Self {
        self.attention = marked.is_some() && self.waiting() == marked;
        self
    }

    pub(crate) fn waiting(&self) -> Option<crate::terminal::Waiting> {
        self.state.and_then(|state| state.waiting(false))
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.program
            .as_deref()
            .is_none_or(crate::agents::is_agent_name)
            && (self.account.is_none() || self.program.is_some())
            && (self.kind.is_none() || self.state == Some(crate::terminal::ProgramState::Blocked))
            && (self.helpers == 0 || self.program.is_some())
            && (!self.attention || self.waiting().is_some())
    }

    pub(crate) fn program_status(&self) -> Option<crate::terminal::ProgramStatus> {
        Some(crate::terminal::ProgramStatus {
            state: self.state?,
            kind: self.kind,
            progress: None,
            title: None,
            message: None,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) enum TerminalControl {
    Input {
        bytes: Vec<u8>,
    },
    Message {
        bytes: Vec<u8>,
    },
    Resize {
        rows: u16,
        cols: u16,
        width_pixels: u32,
        height_pixels: u32,
        cell_width_pixels: u32,
        cell_height_pixels: u32,
        claim: bool,
    },
    Focus {
        focused: bool,
    },
    Interrupt,
    Close,
    Canvas {
        request: crate::canvas::CanvasRequest,
    },
    Agent {
        change: Box<crate::agents::AgentSettings>,
    },
    Seen,
    Changes,
}

#[derive(Debug)]
pub struct CheckpointCut {
    pub checkpoint: crate::terminal::Checkpoint,
    pub next_sequence: u64,
}

#[cfg(feature = "host")]
pub(crate) enum HostRequest {
    ResetPresence {
        owner: Option<String>,
    },
    Connected {
        connection_id: Uuid,
        user_id: String,
        device_id: String,
        lifetime: tokio_util::sync::CancellationToken,
    },
    Bootstrap {
        request_id: Uuid,
        history: bool,
        image_data_bytes: u64,
        reply: oneshot::Sender<std::result::Result<CheckpointCut, Text>>,
    },
    Control {
        connection_id: Uuid,
        control: TerminalControl,
        authorization: tokio_util::sync::CancellationToken,
        reply: oneshot::Sender<std::result::Result<Value, Text>>,
    },
    Disconnected {
        connection_id: Uuid,
    },
    Document {
        connection_id: Uuid,
        key: String,
        name: String,
        reply: oneshot::Sender<std::result::Result<crate::canvas::PipeEnds, Text>>,
    },
    File {
        connection_id: Uuid,
        authorization: tokio_util::sync::CancellationToken,
        file: HostFile,
        to: FileUse,
        following: bool,
        reply: oneshot::Sender<std::result::Result<Value, Text>>,
    },
}

#[cfg(feature = "host")]
pub(crate) enum HostFile {
    Known {
        name: String,
        size: u64,
        digest: [u8; 32],
    },
    Whole(crate::terminal::SentFile),
}

#[cfg(feature = "host")]
#[derive(Clone)]
pub(crate) enum PublishedFrame {
    Metadata(crate::terminal::TerminalMetadata),
    BootstrapBarrier {
        request_id: Uuid,
    },
    Raw {
        sequence: u64,
        bytes: Bytes,
    },
    Resize {
        rows: u16,
        cols: u16,
        cell: crate::terminal::CellPixels,
        at_sequence: u64,
    },
    Closed {
        reason: Text,
        final_sequence: u64,
    },
}

pub(crate) enum RemoteUpdate {
    Ended(TerminalEnd),
    Checkpoint {
        checkpoint: crate::terminal::Checkpoint,
        next_sequence: u64,
    },
    Raw {
        sequence: u64,
        bytes: Bytes,
    },
    Metadata(crate::terminal::TerminalMetadata),
    Resize {
        rows: u16,
        cols: u16,
        cell: crate::terminal::CellPixels,
        at_sequence: u64,
    },
    Resync,
    Closed {
        reason: Text,
    },
    File {
        sent: u64,
        total: u64,
    },
    Stalled(bool),
    Direct(bool),
}

pub(crate) struct RemoteConnection {
    pub session: RemoteSession,
    pub updates: mpsc::Receiver<RemoteUpdate>,
    commands: mpsc::Sender<terminal_connections::RemoteRequest>,
    cancellation: tokio_util::sync::CancellationToken,
}

#[derive(Clone)]
pub(crate) struct RemoteControl {
    commands: mpsc::Sender<terminal_connections::RemoteRequest>,
    cancellation: tokio_util::sync::CancellationToken,
}

impl RemoteConnection {
    pub(crate) fn control_handle(&self) -> RemoteControl {
        RemoteControl {
            commands: self.commands.clone(),
            cancellation: self.cancellation.clone(),
        }
    }

    pub(crate) fn disconnect(&self) {
        self.cancellation.cancel();
    }
}

impl RemoteControl {
    pub(crate) async fn send_control(&self, control: TerminalControl) -> Result<Value> {
        if self.cancellation.is_cancelled() {
            return Err(Error::Closed);
        }
        let (reply, response) = oneshot::channel();
        self.commands
            .try_send(terminal_connections::RemoteRequest::Control { control, reply })
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Closed,
            })?;
        tokio::select! {
            biased;
            result=tokio::time::timeout(CONTROL_TIMEOUT, response)=>
                result.map_err(|_|Error::Text(text!("The session's computer did not confirm the operation, and Kodosi did not send it again.")))?
                    .map_err(|_|unconfirmed())?,
            ()=self.cancellation.cancelled()=>Err(unconfirmed()),
        }
    }

    pub(crate) fn open_pipe(
        &self,
        pipe: Uuid,
        key: String,
        name: String,
    ) -> Result<(crate::canvas::PipeEnds, tokio::task::JoinHandle<()>)> {
        if self.cancellation.is_cancelled() {
            return Err(Error::Closed);
        }
        Ok(terminal_connections::open_pipe(
            self.commands.clone(),
            self.cancellation.clone(),
            (pipe, key, name),
        ))
    }

    pub(crate) fn delivered(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        let admission = if self.cancellation.is_cancelled() {
            Err(unconfirmed())
        } else {
            self.commands
                .try_send(terminal_connections::RemoteRequest::Delivered { reply })
                .map_err(|error| match error {
                    mpsc::error::TrySendError::Full(_) => Error::Busy,
                    mpsc::error::TrySendError::Closed(_) => unconfirmed(),
                })
        };
        let cancellation = self.cancellation.clone();
        async move {
            admission?;
            tokio::select! {
                biased;
                result = tokio::time::timeout(CONTROL_TIMEOUT, response) => result
                    .map_err(|_| Error::Text(text!("The session's computer did not confirm the operation, and Kodosi did not send it again.")))?
                    .map_err(|_| unconfirmed()),
                () = cancellation.cancelled() => Err(unconfirmed()),
            }
        }
    }

    pub(crate) fn send_file(
        &self,
        file: crate::terminal::SentFile,
        to: FileUse,
        following: bool,
    ) -> impl Future<Output = Result<Option<String>>> + Send + use<> {
        const LOST: &str = "The connection to the other computer was lost, so the file did not arrive. Send it again.";
        let (reply, response) = oneshot::channel();
        let admission = if self.cancellation.is_cancelled() {
            Err(invalid(LOST))
        } else {
            self.commands
                .try_send(terminal_connections::RemoteRequest::File {
                    file,
                    to,
                    following,
                    reply,
                })
                .map_err(|error| match error {
                    mpsc::error::TrySendError::Full(_) => Error::Busy,
                    mpsc::error::TrySendError::Closed(_) => invalid(LOST),
                })
        };
        let cancellation = self.cancellation.clone();
        async move {
            admission?;
            tokio::select! {
                biased;
                result = response => result.map_err(|_| invalid(LOST))?,
                () = cancellation.cancelled() => Err(invalid(LOST)),
            }
        }
    }

    pub(crate) async fn request_checkpoint(&self) -> Result<()> {
        if self.cancellation.is_cancelled() {
            return Err(Error::Closed);
        }
        self.commands
            .try_send(terminal_connections::RemoteRequest::Checkpoint)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Closed,
            })
    }
}

impl Drop for RemoteConnection {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

#[cfg(feature = "host")]
pub(crate) type PublicationOutput = tokio::sync::broadcast::Receiver<PublishedFrame>;
#[cfg(feature = "host")]
pub(crate) type PublishedMark = tokio::sync::watch::Receiver<Option<crate::terminal::Waiting>>;

#[cfg(test)]
pub(crate) use backend_client::NotesServer;
#[cfg(test)]
pub(crate) use terminal_connections::RemoteRequest as TestRemoteRequest;
pub(crate) use terminal_connections::{
    CONTROL_TIMEOUT, RECONNECT_WAIT, STABLE_CONNECTION, input_not_sent,
};
pub(crate) use wire::FileUse;
pub(crate) use wire::{Elsewhere, End as TerminalEnd};

#[cfg(test)]
pub(crate) fn test_remote_connection(
    session: RemoteSession,
) -> (
    RemoteConnection,
    mpsc::Receiver<TestRemoteRequest>,
    mpsc::Sender<RemoteUpdate>,
) {
    let (commands, requests) = mpsc::channel(128);
    let (updates_tx, updates) = mpsc::channel(128);
    let connection = RemoteConnection {
        session,
        updates,
        commands,
        cancellation: tokio_util::sync::CancellationToken::new(),
    };
    (connection, requests, updates_tx)
}
