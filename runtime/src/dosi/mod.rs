#[cfg(feature = "host")]
mod adapters;
#[cfg(feature = "host")]
pub(crate) mod attachments;
mod chat;
#[cfg(feature = "host")]
mod context;
mod conversation;
#[cfg(feature = "host")]
mod engine;
#[cfg(feature = "host")]
mod expression;
#[cfg(feature = "host")]
mod folder;
mod live;
mod outbox;
#[cfg(feature = "host")]
mod process;
#[cfg(feature = "host")]
mod receipt;
mod shared;
mod store;
#[cfg(all(test, feature = "host"))]
mod tests;
#[cfg(any(all(test, unix), not(feature = "host")))]
mod viewer;

pub(crate) use chat::{Failure, Message, Output};
#[cfg(feature = "host")]
pub(crate) use conversation::SEARCH_LIMIT;
#[cfg(feature = "host")]
pub(crate) use engine::{Engine, Installed};
#[cfg(feature = "host")]
pub(crate) use folder::SKILL;
#[cfg(any(all(test, unix), not(feature = "host")))]
pub(crate) use viewer::Viewer;

use serde::{Deserialize, Serialize};

use crate::agents::{Agent, AgentChoice};

pub const MAX_MESSAGE_BYTES: usize = 24 * 1024;
pub const MAX_INSTRUCTIONS_BYTES: usize = 32 * 1024;
pub const MAX_MEMORY_BYTES: usize = 12 * 1024;
pub const MAX_MEMORY_LINES: usize = 200;
pub const MAX_QUESTION_BYTES: usize = 1024;
pub const MAX_OPTION_BYTES: usize = 200;
pub const MAX_OPTIONS: usize = 8;
pub const MAX_ANSWER_BYTES: usize = 1024;
pub const TOKEN_VARIABLE: &str = "KODOSI_DOSI_TOKEN";

pub const AGENTS: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::Copilot];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiContext {
    #[serde(default)]
    pub terminal: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiState {
    Idle,
    Working,
    Stopping,
    Connecting,
    Unavailable,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiSnapshot {
    pub state: DosiState,
    pub working_here: bool,
    pub setup: AgentChoice,
    pub agents: Vec<DosiAgent>,
    pub instructions_edited: bool,
    pub memory_edited: bool,
    pub folder: String,
    pub shared: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_problem: Option<crate::text::Text>,
    pub remote: Option<DosiRemote>,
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
pub struct DosiRemote {
    pub computer: String,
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
        action: DosiAction,
        target: Option<DosiTarget>,
        text: Option<String>,
        status: DosiToolStatus,
        output: Option<String>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiAction {
    Look,
    Read,
    Type,
    Press,
    Start,
    Interrupt,
    Close,
    Show,
    Wait,
    Post,
    Run,
    Write,
    Edit,
    Search,
    Fetch,
    Plan,
    Delegate,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiTarget {
    pub kind: DosiTargetKind,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiTargetKind {
    Terminal,
    Terminals,
    Project,
    Projects,
    Agent,
    File,
    Url,
    Query,
    Command,
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiToolStatus {
    Running,
    Done,
    Failed,
}

impl DosiBody {
    pub fn deed(&self) -> Option<String> {
        let Self::Tool {
            action,
            target,
            text,
            ..
        } = self
        else {
            return None;
        };
        let target = target.as_ref().map(|target| match target.kind {
            DosiTargetKind::Terminal => format!("the session {}", target.value),
            DosiTargetKind::Project => format!("the project {}", target.value),
            DosiTargetKind::Terminals => "the sessions".to_owned(),
            DosiTargetKind::Projects => "the projects".to_owned(),
            _ => target.value.clone(),
        });
        let line = format!("{} {}", action.done(), target.unwrap_or_default());
        let line = line.trim_end();
        Some(
            text.as_ref()
                .map_or_else(|| line.to_owned(), |text| format!("{line}: {text}")),
        )
    }
}

#[cfg(feature = "talk")]
impl DosiBody {
    pub(crate) fn doing(&self) -> Option<String> {
        let Self::Tool { action, target, .. } = self else {
            return None;
        };
        let kind = target.as_ref().map(|target| target.kind);
        let name = target.as_ref().map_or("", |target| target.value.trim());
        let named = match kind {
            Some(DosiTargetKind::Terminal) if !name.is_empty() => {
                Some(format!("the session {name}"))
            }
            Some(DosiTargetKind::Project) if !name.is_empty() => {
                Some(format!("the project {name}"))
            }
            Some(DosiTargetKind::Terminals) => Some("your sessions".to_owned()),
            Some(DosiTargetKind::Projects) => Some("your projects".to_owned()),
            Some(DosiTargetKind::Agent) if *action == DosiAction::Look => {
                Some("your agents".to_owned())
            }
            Some(DosiTargetKind::Agent) if *action == DosiAction::Start && !name.is_empty() => {
                Some(format!("the agent {name}"))
            }
            _ => None,
        };
        Some(match named {
            Some(named) if action.takes_a_target() => format!("{} {named}.", action.doing()),
            _ if *action == DosiAction::Read && kind == Some(DosiTargetKind::File) => {
                "Reading a file.".to_owned()
            }
            _ => format!("{}.", action.doing_alone()),
        })
    }
}

#[cfg(feature = "talk")]
impl DosiAction {
    const fn doing(self) -> &'static str {
        match self {
            Self::Look => "Looking at",
            Self::Read => "Reading",
            Self::Type => "Writing to",
            Self::Press => "Pressing keys in",
            Self::Start => "Starting",
            Self::Interrupt => "Interrupting",
            Self::Close => "Closing",
            Self::Show => "Showing",
            Self::Wait => "Waiting for",
            Self::Post => "Posting in",
            Self::Run
            | Self::Write
            | Self::Edit
            | Self::Search
            | Self::Fetch
            | Self::Plan
            | Self::Delegate
            | Self::Other => "",
        }
    }

    const fn takes_a_target(self) -> bool {
        !self.doing().is_empty()
    }

    const fn doing_alone(self) -> &'static str {
        match self {
            Self::Look => "Taking a look",
            Self::Read => "Reading",
            Self::Type => "Writing",
            Self::Press => "Pressing keys",
            Self::Start => "Starting it",
            Self::Interrupt => "Interrupting it",
            Self::Close => "Closing it",
            Self::Show => "Showing it",
            Self::Wait => "Waiting",
            Self::Post => "Posting",
            Self::Run => "Running a command",
            Self::Write => "Writing a file",
            Self::Edit => "Changing a file",
            Self::Search => "I'm looking that up",
            Self::Fetch => "Reading a web page",
            Self::Plan => "Making a plan",
            Self::Delegate => "Asking a helper agent",
            Self::Other => "Working on it",
        }
    }
}

impl DosiAction {
    const fn done(self) -> &'static str {
        match self {
            Self::Look => "looked at",
            Self::Read => "read",
            Self::Type => "typed in",
            Self::Press => "pressed keys in",
            Self::Start => "started",
            Self::Interrupt => "interrupted",
            Self::Close => "closed",
            Self::Show => "showed",
            Self::Wait => "waited for",
            Self::Post => "posted in",
            Self::Run => "ran",
            Self::Write => "wrote",
            Self::Edit => "changed",
            Self::Search => "searched for",
            Self::Fetch => "fetched",
            Self::Plan => "made a plan",
            Self::Delegate => "asked a helper agent:",
            Self::Other => "used",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiTone {
    Stopped,
    Failed,
    SignIn,
    Fresh,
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
pub struct DosiInstructions {
    pub text: String,
    pub edited: bool,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiEntry {
    pub sequence: u64,
    pub mine: bool,
    pub device: String,
    pub record: DosiRecord,
}

#[cfg(feature = "host")]
#[derive(Clone)]
pub(crate) enum WorkspaceEdit {
    Instructions(Option<String>),
    Memory(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedText {
    pub text: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DosiLog {
    pub entries: Vec<DosiEntry>,
    pub sequence: u64,
    pub instructions: Option<SharedText>,
    pub memory: Option<SharedText>,
    pub reset: bool,
    pub devices: std::collections::BTreeSet<String>,
}

fn memory_lines(text: &str) -> usize {
    text.trim_end_matches(['\r', '\n']).lines().count()
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MemoryUsage {
    pub lines: usize,
    pub valid: bool,
}

pub fn memory_usage(text: &str) -> MemoryUsage {
    let lines = memory_lines(text);
    let fits = text.len() <= MAX_MEMORY_BYTES && lines <= MAX_MEMORY_LINES;
    MemoryUsage {
        lines,
        valid: !text.contains('\0') && (fits || text.trim().is_empty()),
    }
}

pub(crate) fn check_memory(text: &str) -> crate::Result<()> {
    if memory_usage(text).valid {
        return Ok(());
    }
    if text.contains('\0') {
        return Err(crate::Error::Invalid(
            "memory must not contain NUL bytes".to_owned(),
        ));
    }
    Err(crate::Error::Refused(text!(
        "Dosi's memory has at most {lines} lines and {kib} KB.",
        lines = MAX_MEMORY_LINES,
        kib = MAX_MEMORY_BYTES / 1024,
    )))
}

#[cfg(feature = "host")]
pub(crate) fn runs_on(agent: Agent) -> bool {
    AGENTS.contains(&agent)
}
