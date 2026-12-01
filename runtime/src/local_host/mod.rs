use futures_util::StreamExt as _;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{Semaphore, broadcast, watch},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    CommandEnvelope, Error, Event, EventBody, HostKind, Result, RuntimeHandle,
    protocol::{ClientKind, SessionKind},
    terminal,
};

const VERSION: u32 = crate::protocol::VERSION;
const STOP_WAIT: Duration = Duration::from_secs(5);
const MAX_FRAME: usize = 8 * 1024 * 1024 + 64 * 1024;
const MAX_CONNECTIONS: usize = 64;
const HELLO_TIMEOUT: Duration = Duration::from_secs(3);
const STOPPING_HOST_WAIT: Duration = Duration::from_secs(1);
const STOPPING_HOST_RETRY: Duration = Duration::from_millis(20);
const ACCOUNT_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hello {
    version: u32,
    root: String,
    session_id: Option<Uuid>,
    /// The video pipe whose frames and messages this connection carries to the app.
    pipe: Option<Uuid>,
    /// A client of another version may not say what it is, and still learns which version this
    /// host speaks. Without a word it counts as a command, which answers no questions.
    #[serde(default = "a_command")]
    client: ClientKind,
}

const fn a_command() -> ClientKind {
    ClientKind::Command
}
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Welcome {
    version: u32,
    error: Option<String>,
    #[serde(default)]
    events: Vec<Value>,
    #[serde(default)]
    host: Option<HostDescription>,
    #[serde(default)]
    terminals: usize,
    #[serde(default)]
    terminal: Option<TerminalWelcome>,
    #[serde(default)]
    refusal: Option<Refusal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Refusal {
    Busy,
    Stopped,
    NotFound,
    Stale,
}
impl Refusal {
    const fn of(error: &Error) -> Option<Self> {
        match error {
            Error::Busy => Some(Self::Busy),
            Error::Stopped => Some(Self::Stopped),
            Error::NotFound => Some(Self::NotFound),
            Error::Stale => Some(Self::Stale),
            _ => None,
        }
    }
    const fn error(self) -> Error {
        match self {
            Self::Busy => Error::Busy,
            Self::Stopped => Error::Stopped,
            Self::NotFound => Error::NotFound,
            Self::Stale => Error::Stale,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalWelcome {
    pub incarnation_id: Uuid,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ClientRequest {
    Command {
        command: Value,
    },
    Stop {
        force: bool,
        /// The host stops to install an update and comes right back.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        update: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostDescription {
    pub pid: u32,
    pub kind: HostKind,
}

pub(crate) fn local_sessions(events: &[Event]) -> usize {
    events
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            EventBody::SessionsSnapshot { sessions } => Some(
                sessions
                    .iter()
                    .filter(|session| session.kind == SessionKind::Local)
                    .count(),
            ),
            _ => None,
        })
        .unwrap_or(0)
}

fn stop_permission(
    kind: HostKind,
    force: bool,
    local_sessions: usize,
) -> std::result::Result<(), crate::text::Text> {
    if kind == HostKind::Foreground {
        return Err(text!(
            "You started this host with `kodosi host`. Stop it from its terminal."
        ));
    }
    if force {
        return Ok(());
    }
    if local_sessions > 0 {
        return Err(text!(
            "Sessions that still run on this host: {count}. Close them first.",
            count = local_sessions
        ));
    }
    Ok(())
}

mod app;
mod client;
mod framing;
mod server;

pub use app::{
    AppClaim, Forwarded, MAX_ACTIVATION_BYTES, claim_app, forward_activation, serve_activations,
};
pub use client::{
    Client, Commands, Events, TerminalClient, VideoClient, connect_or_start, stop_other_host,
};
use framing::{
    CONTROL, DATA, INPUT, REFRESH, RESIZE, TERMINAL_FRAME_MAX, VIDEO_FRAME_MAX, checkpoint_frame,
    control_frame, read_frame, read_json, read_took, resize_frame, write_frame, write_json,
    write_shown,
};
pub use framing::{
    FrameReader, TerminalFrame, input_ack_frame, read_shown, read_terminal, write_control,
    write_input, write_refresh, write_resize, write_took,
};
pub use server::{LocalServer, serve};
use server::{endpoint, local_error, lock_root, next_client, role_endpoint, root_identity};

pub(crate) fn namespace(root: &Path) -> String {
    root_identity(root)[..24].to_owned()
}

#[cfg(test)]
mod tests;
