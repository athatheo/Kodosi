//! Dosi as every device sees it: the conversation, its rows and the limits of what goes into it.

#[cfg(feature = "host")]
pub(crate) mod attachments;
mod chat;
mod conversation;
#[cfg(feature = "host")]
mod engine;
mod files;
mod live;
mod outbox;
#[cfg(feature = "host")]
pub(crate) mod receipt;
mod rows;
mod shared;
mod status;
mod store;
#[cfg(all(test, feature = "host"))]
mod tests;
mod words;

#[cfg(feature = "phone")]
pub(crate) use chat::Account;
pub(crate) use chat::{Chat, Output, off};
#[cfg(feature = "host")]
pub(crate) use conversation::SEARCH_LIMIT;
#[cfg(feature = "host")]
pub(crate) use engine::{Engine, Installed, SKILL, WorkspaceEdit, WorkspaceResult, WorkspaceWrite};
pub(crate) use files::check_memory;
pub use files::{
    DosiFile, DosiFileText, MAX_INSTRUCTIONS_BYTES, MAX_MEMORY_BYTES, MAX_MEMORY_LINES,
    MemoryUsage, PerFile, SharedText, memory_usage,
};
pub(crate) use rows::rows;
pub use rows::{DosiPlace, DosiRow, DosiRowKind, DosiWork};
pub use status::{DosiMood, DosiState, DosiStatus};

use serde::{Deserialize, Serialize};

use crate::{
    agents::{Agent, AgentChoice},
    chat::FromNote,
    deeds::{Deed, DeedTarget},
};

pub const MAX_MESSAGE_BYTES: usize = 24 * 1024;
pub const MAX_QUESTION_BYTES: usize = 1024;
pub const MAX_OPTION_BYTES: usize = 200;
pub const MAX_OPTIONS: usize = 8;
pub const MAX_ANSWER_BYTES: usize = 1024;
pub const TOKEN_VARIABLE: &str = "KODOSI_DOSI_TOKEN";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiContext {
    #[serde(default)]
    pub terminal: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiSnapshot {
    pub setup: AgentChoice,
    pub agents: Vec<DosiAgent>,
    pub instructions_edited: bool,
    pub memory_edited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions_problem: Option<crate::text::Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_problem: Option<crate::text::Text>,
    pub folder: String,
    pub shared: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_problem: Option<crate::text::Text>,
    pub conversation: Option<DosiConversation>,
    pub items: Vec<DosiItem>,
    pub earlier: bool,
    pub queued: Vec<DosiQueued>,
    pub asks: Vec<DosiAsk>,
    pub last: Option<DosiComputer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiComputer {
    pub device: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiAsk {
    pub item: String,
    pub computer: DosiComputer,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancellation: Option<crate::text::Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiAgent {
    pub agent: Agent,
    pub installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiConversation {
    pub id: String,
    pub started_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiQueued {
    pub id: String,
    pub text: String,
    /// The note that the person asks about, apart from the words. Only an app gets it so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_note: Option<FromNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<DosiAttachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<DosiVoice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiVoice {
    Local,
    Soniox,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiAttachment {
    pub name: String,
    pub sha256: String,
}

#[cfg(feature = "host")]
impl DosiAttachment {
    pub(crate) fn words<'a>(text: &'a str, files: &[Self]) -> std::borrow::Cow<'a, str> {
        if files.is_empty() {
            return text.into();
        }
        let names = files
            .iter()
            .map(|file| file.name.as_str())
            .collect::<Vec<_>>();
        let separator = if text.is_empty() { "" } else { "\n" };
        format!(
            "{text}{separator}[Kodosi] Attached files: {}",
            serde_json::json!(names)
        )
        .into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiItem {
    pub id: String,
    pub turn: String,
    pub at: i64,
    pub body: DosiBody,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiLive {
    pub turn: String,
    pub items: Vec<DosiLiveItem>,
    /// Unfinished messages the agent took back before they reached the log.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retracted: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiLiveItem {
    pub item: DosiItem,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DosiBody {
    Person {
        text: String,
        /// The note associated with the question, separate from the text. Send it only to the app. Keep it
        /// out of the log.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_note: Option<FromNote>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<DosiAttachment>,
    },
    Text {
        text: String,
        live: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emotion: Option<crate::speech::Emotion>,
    },
    Reasoning {
        text: String,
        live: bool,
        seconds: Option<u32>,
    },
    Tool {
        action: Deed,
        target: Option<DosiTarget>,
        text: Option<String>,
        status: DosiToolStatus,
        output: Option<String>,
        /// The step text for the app. Keep it out of the log.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        words: Option<DosiWords>,
    },
    Question {
        question: String,
        options: Vec<String>,
        keys: Vec<String>,
        multiple: bool,
        terminal: Option<String>,
        answer: Option<Vec<String>>,
    },
    Notice {
        tone: DosiTone,
        text: Option<String>,
    },
}

/// The whole step, and alone what was typed or pressed, for the terminal where it happened.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiWords {
    pub step: crate::text::Text,
    pub said: crate::text::Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiTarget {
    pub kind: DeedTarget,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<CanvasTarget>,
}

/// The display text can be shortened. The item key and the writer's device cannot.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasTarget {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiToolStatus {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiTone {
    Stopped,
    Failed,
    SignIn,
    Fresh,
    /// Words that did not get where they should. The text says all of it.
    Unsent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiFound {
    pub id: String,
    pub at: i64,
    pub person: bool,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiPage {
    pub items: Vec<DosiItem>,
    pub earlier: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "record",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DosiRecord {
    Begin {
        conversation: String,
    },
    Turn {
        conversation: String,
        turn: String,
        open: bool,
        computer: String,
        at: i64,
    },
    Stop {
        turn: String,
    },
    Item {
        conversation: String,
        item: DosiItem,
    },
    Ask {
        conversation: String,
        computer: DosiComputer,
        context: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice: Option<DosiVoice>,
        item: DosiItem,
    },
}

impl DosiRecord {
    /// Whether it has words of the person: a message, or an answer to a question.
    fn from_person(&self) -> bool {
        match self {
            Self::Ask { .. } => true,
            Self::Item { item, .. } => match &item.body {
                DosiBody::Person { .. } => true,
                DosiBody::Question { answer, .. } => {
                    answer.as_ref().is_some_and(|answer| !answer.is_empty())
                }
                _ => false,
            },
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiEntry {
    pub sequence: u64,
    pub mine: bool,
    pub device: String,
    pub record: DosiRecord,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DosiLog {
    pub entries: Vec<DosiEntry>,
    pub sequence: u64,
    pub files: PerFile<Option<SharedText>>,
    pub reset: bool,
    pub devices: std::collections::BTreeSet<String>,
}
