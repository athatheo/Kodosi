//! How a command ends.

use kodosi_protocol_derive::Event;
use serde::{Deserialize, Serialize};

use super::{
    Befriended, EventBody, FolderList, Meeting, MeetingReport, SessionDetail, WakeDetails,
    WakeSignal,
};
use crate::{
    Error, Result,
    agents::{AgentChoice, AgentsShown},
    canvas::{BrowserStatus, CanvasAnswer},
    chat::ChatDraft,
    dosi::{DosiFileText, DosiFound, DosiLive, DosiPage},
    projects::{Issue, providers::RepositoryList},
    provider::{ConversationListPage, ConversationPage, ProviderInfo},
    shared_screen::SharedScreen,
    text::Text,
};

/// What a failure means for the person, beyond its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCause {
    /// They said No in the app, or gave no answer. They know.
    Declined,
    /// Nothing was sent, so the words stay and can be sent again.
    NotSent,
    /// Only what is shown was not renewed. Kodosi tries again by itself.
    Refresh,
    /// Nobody knows whether it worked.
    TimedOut,
}

/// What a command brought back, by the name of the command. The others only say that they worked.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(tag = "operation", rename_all_fields = "camelCase")]
pub enum Reply {
    #[serde(rename = "devices.link.offer")]
    DeviceOffer { text: String, qr: Vec<String> },
    #[serde(rename = "devices.link.check")]
    DeviceLabel { device_label: String },
    #[serde(rename = "devices.link.approve")]
    DeviceApproved { device_label: String },
    #[serde(rename = "devices.recovery.create")]
    RecoveryKey { key: String },
    #[serde(rename = "friends.invite")]
    Invite { text: String, qr: Vec<String> },
    #[serde(rename = "friends.befriend")]
    Befriended { befriended: Befriended },
    #[serde(rename = "session.create")]
    Created { session_id: String },
    /// Its computer is offline, so the session closes later.
    #[serde(rename = "session.close")]
    Closes { text: String },
    #[serde(rename = "session.read")]
    Read { text: String },
    #[serde(rename = "codeDraft.list")]
    CodeDrafts { ids: Vec<String> },
    #[serde(rename = "codeDraft.recover")]
    CodeRecovery {
        id: Option<String>,
        path: Option<String>,
        draft: Option<super::CodeDraft>,
    },
    #[serde(rename = "codeDraft.read")]
    CodeDraft { draft: Option<super::CodeDraft> },
    #[serde(rename = "draft.read")]
    Draft { draft: ChatDraft },
    #[serde(rename = "session.suggestBranch")]
    Branch { branch: String },
    #[serde(rename = "session.details")]
    Details {
        details_version: u64,
        /// Left out when the one who asked has this version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<Vec<SessionDetail>>,
    },
    #[serde(rename = "project.act")]
    Acted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issues: Option<Vec<Issue>>,
    },
    #[serde(rename = "canvas.request")]
    CanvasAnswer { answer: CanvasAnswer },
    #[serde(rename = "canvas.attach")]
    CanvasAttached { answer: CanvasAnswer },
    #[serde(rename = "canvas.show")]
    CanvasShown { answer: CanvasAnswer },
    #[serde(rename = "canvas.browser")]
    CanvasBrowsed { answer: CanvasAnswer },
    #[serde(rename = "canvas.document")]
    CanvasDocument { answer: CanvasAnswer },
    #[serde(rename = "canvas.desktop")]
    CanvasDesktop { answer: CanvasAnswer },
    #[serde(rename = "browser.status")]
    Browser {
        #[serde(flatten)]
        browser: BrowserStatus,
    },
    #[serde(rename = "browser.copy")]
    SignInsCopied { sites: u64 },
    #[serde(rename = "browser.forget")]
    SignInsForgotten { sites: u64 },
    #[serde(rename = "screen.status")]
    Screen {
        #[serde(flatten)]
        screen: SharedScreen,
    },
    #[serde(rename = "screen.allow")]
    ScreenAllowed {
        #[serde(flatten)]
        screen: SharedScreen,
    },
    #[serde(rename = "chat.picture")]
    Picture { file: String },
    #[serde(rename = "provider.discoverConversations")]
    Conversations { result: ConversationListPage },
    #[serde(rename = "provider.readConversation")]
    Conversation { result: ConversationPage },
    #[serde(rename = "provider.inspect")]
    Provider { result: ProviderInfo },
    /// Nothing when the asker has seen it all.
    #[serde(rename = "agents.read")]
    Agents { agents: Option<AgentsShown> },
    #[serde(rename = "agents.choose")]
    AgentChoice { choice: AgentChoice },
    #[serde(rename = "folders.list")]
    Folders { folders: FolderList },
    #[serde(rename = "repositories.list")]
    Repositories { repositories: RepositoryList },
    #[serde(rename = "power.describe")]
    Wakes { wake: WakeDetails },
    #[serde(rename = "power.tested")]
    WakesNow { wake: WakeDetails },
    #[serde(rename = "power.signal")]
    Signaled { signal: WakeSignal },
    #[serde(rename = "dosi.file.read")]
    DosiFile { file: DosiFileText },
    #[serde(rename = "dosi.file.write")]
    DosiFileSaved { file: DosiFileText },
    #[serde(rename = "dosi.history")]
    DosiHistory { page: DosiPage },
    #[serde(rename = "dosi.live")]
    DosiLive {
        live_version: u64,
        /// Left out when the one who asked has this version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        live: Option<DosiLive>,
    },
    #[serde(rename = "dosi.search")]
    DosiFound { found: Vec<DosiFound> },
    #[serde(rename = "dosi.read")]
    DosiRead { found: Vec<DosiFound> },
    #[serde(rename = "meeting.start")]
    MeetingStarted { meeting: Meeting },
    #[serde(rename = "meeting.control")]
    MeetingReport { report: MeetingReport },
}

impl EventBody {
    /// The answer of a command that worked, with nothing more to say.
    pub fn done(request: &str, operation: &str) -> Self {
        Self::CommandDone {
            request_id: request.to_owned(),
            operation: operation.to_owned(),
        }
    }

    /// The answer that says why a command did not happen.
    pub fn failed(
        request: &str,
        operation: &str,
        message: Text,
        cause: Option<ErrorCause>,
    ) -> Self {
        Self::CommandError {
            request_id: request.to_owned(),
            operation: operation.to_owned(),
            message,
            cause,
        }
    }

    /// What the command brought back that this event answers, or why it failed.
    pub(crate) fn ended(self) -> Result<Option<Reply>> {
        match self {
            Self::CommandDone { .. } => Ok(None),
            Self::CommandResult { reply, .. } => Ok(Some(reply)),
            Self::CommandError { message, .. } => Err(Error::Refused(message)),
            _ => Err(Error::Text(crate::error::other_version())),
        }
    }
}
