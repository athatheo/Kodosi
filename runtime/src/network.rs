//! What the engine hears from Kodosi's server and from the person's other devices, and what it
//! tells them.

use std::{collections::BTreeSet, path::PathBuf};

use reqwest::Url;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    EventBody,
    protocol::{DeviceReset, Reply},
    text::Text,
};

mod backend_client;
#[cfg(test)]
pub(crate) mod fake_backend;
mod http;
mod names;
mod pace;
mod proofs;
mod remote;
mod terminal_connections;
mod wire;

#[cfg(test)]
mod tests;

pub use crate::error::network::Error;
pub(crate) use crate::error::network::{
    Result, connection_lost, file_lost, foreign_host, hosted_elsewhere, invalid, new_identity,
    not_sent, shared_with_project, sharing_changed, unconfirmed, untrusted,
};
pub(crate) use backend_client::BackendClient;
#[cfg(test)]
pub(crate) use backend_client::NotesServer;
#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) use backend_client::device_label;
pub(crate) use backend_client::host_label;
pub(crate) use backend_client::{
    DELETION_LIFE, LINK_LIFE, Marked, NoteWrite, NotesPage, Over, ProjectMember, SIGN_IN_LIFE,
    SavedSignIn, SignIn, Waits, shareable,
};
pub(crate) use pace::{Backoff, Moment, WAY, stagger};
#[cfg(test)]
pub(crate) use remote::test_remote_connection;
pub(crate) use remote::{RemoteConnection, RemoteControl, RemoteUpdate};
#[cfg(feature = "host")]
pub(crate) use terminal_connections::{
    Answering, HostFile, HostRequest, PublicationOutput, PublishedFrame, PublishedStatus,
};
pub(crate) use terminal_connections::{
    CONTROL_TIMEOUT, Carried, CheckpointCut, LATE, RECONNECT_WAIT, STABLE_CONNECTION,
    TerminalControl, TypingLine, Words, is_too_old,
};
#[cfg(test)]
pub(crate) use terminal_connections::{RemoteRequest as TestRemoteRequest, test_pipe_message};
pub(crate) use wire::{Elsewhere, End as TerminalEnd, FileUse, TerminalNotice};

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
    pub event: NetworkEvent,
}

#[derive(Debug, Clone)]
pub(crate) enum NetworkEvent {
    /// The apps get it as it is.
    App(EventBody),
    Account(AccountNews),
    /// The projects, and which of them the server marks as unread.
    Projects {
        list: EventBody,
        marked: BTreeSet<String>,
    },
    ProjectMark {
        project: Uuid,
        unread: bool,
    },
    Sessions(Vec<RemoteSession>),
    #[cfg(feature = "host")]
    Sharing(SessionSharing),
    Terminal(TerminalNotice),
    /// The computers of this account that are online, while the connection tells.
    Hosts(Option<Vec<String>>),
    /// Where else the person is, while the connection tells.
    Elsewhere(Option<Elsewhere>),
    Dosi(Option<u64>),
    Notes(Option<u64>),
    Speech,
}

impl From<EventBody> for NetworkEvent {
    fn from(event: EventBody) -> Self {
        Self::App(event)
    }
}

/// What happened to the sign-in of this device.
#[derive(Debug, Clone)]
pub(crate) enum AccountNews {
    /// Another person or nobody is signed in, a saved sign-in waits for something else, or the
    /// trust in this device changed.
    Changed,
    /// The page that signs the person in, with the code that they type there if it asks for one.
    Page {
        address: String,
        code: Option<String>,
    },
    Finishing,
    /// This device waits until it may start fresh, or it does not.
    Reset(Option<DeviceReset>),
    /// The code that another device has to take, as text and for a camera.
    LinkCode {
        code: String,
        qr: Vec<String>,
    },
    /// The other device did not approve this one, with the reason if the person can use it.
    LinkEnded(Option<Text>),
    /// The page where the person confirms that the account goes.
    DeletionPage(String),
}

impl From<AccountNews> for NetworkEvent {
    fn from(news: AccountNews) -> Self {
        Self::Account(news)
    }
}

/// Whom a session of this computer is shared with.
#[cfg(feature = "host")]
#[derive(Debug, Clone)]
pub(crate) struct SessionSharing {
    pub session: Uuid,
    pub incarnation: Uuid,
    pub shared_with: Vec<String>,
    pub project: Option<Uuid>,
    pub project_sequence: u64,
}

#[derive(Debug)]
pub(crate) struct BackendReply {
    pub generation: u64,
    pub user_id: Option<String>,
    pub answer: Answered,
}

/// How a command that worked is answered.
#[derive(Debug)]
pub(crate) enum Answered {
    /// With an event that comes later.
    Later,
    Done,
    With(Reply),
}

/// A session of before this computer started again, and its run.
#[cfg(feature = "host")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Earlier {
    pub id: Uuid,
    pub run: Uuid,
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
    pub restored_from: Option<Earlier>,
    pub dosi: bool,
}

/// A session of this computer that others may reach: what it is, and the ways in and out of it.
#[cfg(feature = "host")]
pub(crate) struct ToPublish {
    pub session: LocalPublication,
    pub requests: tokio::sync::mpsc::Sender<HostRequest>,
    pub output: PublicationOutput,
    pub status: PublishedStatus,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "the server's facts of a session"
)]
#[derive(Debug, Clone)]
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
