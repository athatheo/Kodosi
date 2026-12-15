use serde::{Deserialize, Serialize};

#[cfg(all(feature = "host", unix))]
mod acp;
#[cfg(feature = "host")]
mod agent;
#[cfg(feature = "host")]
mod antigravity;
#[cfg(feature = "host")]
mod claude;
#[cfg(feature = "host")]
mod codex;
#[cfg(feature = "host")]
mod codex_link;
#[cfg(feature = "host")]
mod copilot;
#[cfg(feature = "host")]
mod diff;
#[cfg(feature = "host")]
mod form;
#[cfg(feature = "host")]
mod http;
#[cfg(feature = "host")]
mod link;
#[cfg(feature = "host")]
mod mention;
#[cfg(feature = "host")]
mod pictures;
#[cfg(feature = "host")]
pub(crate) mod relay;
#[cfg(feature = "host")]
mod room;
#[cfg(feature = "host")]
mod state;
#[cfg(all(test, feature = "host"))]
mod tests;
mod transcript;

#[cfg(all(feature = "host", unix))]
pub(crate) use acp::{Choices as AcpChoices, run as run_acp};
#[cfg(feature = "host")]
pub(crate) use claude::MODULE as CLAUDE_MODULE;
#[cfg(feature = "host")]
pub(crate) use copilot::{
    EXTENSION as COPILOT_EXTENSION, tool_succeeded as copilot_tool_succeeded,
};
#[cfg(feature = "host")]
pub(crate) use link::{Links, SessionChat, report_shown};
#[cfg(feature = "host")]
pub(crate) use mention::Peer;
#[cfg(feature = "host")]
pub(crate) use room::ChatHandle;
pub(crate) use transcript::transcript;

#[cfg(feature = "host")]
pub(crate) const CHAT_MODULE: &str = include_str!("../../links/chat.mjs");
#[cfg(feature = "host")]
pub(crate) const LINK_VARIABLE: &str = "KODOSI_AGENT_LINK";
#[cfg(feature = "host")]
pub(crate) const PIPE_VARIABLE: &str = "KODOSI_AGENT_PIPE";
#[cfg(feature = "host")]
pub(crate) const CODEX_VARIABLE: &str = "KODOSI_CODEX_SERVER";

pub const CHAT_PIPE: &str = "chat";
pub const MOST_MESSAGE_ID: usize = 64;

pub fn is_message_id(id: &str) -> bool {
    (1..=MOST_MESSAGE_ID).contains(&id.len())
}
#[cfg(feature = "host")]
const MOST_ITEMS: usize = 400;
#[cfg(feature = "host")]
const MOST_QUEUED: usize = 16;
#[cfg(feature = "host")]
const MOST_MESSAGE: usize = 64 * 1024;
#[cfg(feature = "host")]
const MOST_CALLS: usize = 2048;
#[cfg(feature = "host")]
const MOST_QUESTIONS: usize = 8;
#[cfg(feature = "host")]
const MOST_OPTIONS: usize = 16;
#[cfg(feature = "host")]
const MOST_TEXT: usize = 48 * 1024;
#[cfg(feature = "host")]
const MOST_OUTPUT: usize = 4 * 1024;
#[cfg(feature = "host")]
const MOST_TARGET: usize = 400;
#[cfg(feature = "host")]
const MOST_LINES: usize = 160;
#[cfg(feature = "host")]
const MOST_ASKS: usize = 16;
#[cfg(feature = "host")]
const MOST_TASKS: usize = 64;
#[cfg(feature = "host")]
const MOST_COMMANDS: usize = 256;
#[cfg(feature = "host")]
const MOST_SETTINGS: usize = 256;
#[cfg(feature = "host")]
const MOST_CHOICES: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatFrame {
    Snapshot(Box<ChatSnapshot>),
    Update(ChatUpdate),
    AnswerRejected(String),
    #[serde(rename_all = "camelCase")]
    Sent {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refusal: Option<crate::text::Text>,
    },
    #[serde(rename_all = "camelCase")]
    Picture {
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        small: bool,
        offset: u64,
        total: u64,
        data: String,
    },
}

pub const SMALL_PICTURE_SIDE: u32 = 640;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatSnapshot {
    pub destination: String,
    pub revision: u64,
    pub state: ChatState,
    /// The separate activity line. Absent when live content already shows progress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<ChatNow>,
    pub facts: ChatFacts,
    pub items: Vec<ChatItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<ChatAsk>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<ChatQueued>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<ChatTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<ChatHelper>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<ChatCommand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<ChatSetting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<ChatPeer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatUpdate {
    pub revision: u64,
    pub changes: Vec<ChatChange>,
}

/// After appending, keep these many UTF-16 units from each end of the
/// preview. The host picks the boundaries, including for non-BMP text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatClip {
    pub head: u32,
    pub tail: u32,
    pub separator: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum ChatChange {
    Insert {
        index: u32,
        items: Vec<ChatItem>,
    },
    Item {
        item: ChatItem,
    },
    Text {
        id: String,
        text: String,
    },
    ToolText {
        id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<ChatClip>,
    },
    Remove {
        id: String,
    },
    Asks {
        asks: Vec<ChatAsk>,
    },
    Queued {
        queued: Vec<ChatQueued>,
    },
    Tasks {
        tasks: Vec<ChatTask>,
    },
    Helpers {
        helpers: Vec<ChatHelper>,
    },
    Commands {
        commands: Vec<ChatCommand>,
    },
    Settings {
        settings: Vec<ChatSetting>,
    },
    Peers {
        peers: Vec<ChatPeer>,
    },
    Facts {
        facts: Box<ChatFacts>,
    },
    State {
        state: ChatState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        now: Option<ChatNow>,
    },
    Reset {
        destination: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ChatState {
    #[default]
    Away,
    Idle,
    Working,
    Asking,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatNow {
    Thinking,
    Waiting,
    Retrying,
    Writing,
    Tool { item: String },
    Compacting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatItem {
    pub id: String,
    pub at: u64,
    pub body: ChatBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatBody {
    Person {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<ChatPerson>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relay: Option<ChatRelay>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<ChatMention>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handoff: Option<ChatMention>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<ChatPicture>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<ChatFile>,
    },
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        live: bool,
    },
    Reasoning {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        live: bool,
    },
    CanvasFile {
        key: String,
        name: String,
    },
    Sources {
        sources: Vec<ChatSource>,
    },
    Tool {
        tool: Box<ChatTool>,
    },
    Pictures {
        pictures: Vec<ChatPicture>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
    Turn {
        end: TurnEnd,
        ms: u64,
    },
    Note {
        note: ChatNote,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum TurnEnd {
    Done,
    Stopped,
    Failed,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatNote {
    Compacted,
    Reverted,
    SignedOut,
    Recap {
        text: String,
    },
    Failed {
        error: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatTool {
    pub name: String,
    pub kind: ToolKind,
    pub state: ToolState,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<ToolDetail>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<ChatPicture>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ToolKind {
    Command,
    Read,
    Edit,
    Write,
    Search,
    Web,
    Agent,
    Skill,
    Question,
    Plan,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ToolState {
    Preparing,
    Asking,
    Running,
    Done,
    Failed,
    Denied,
    Stopped,
}

impl ToolState {
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Preparing | Self::Asking | Self::Running)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolDetail {
    Command {
        command: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        output: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        background: bool,
    },
    Change {
        path: String,
        added: u32,
        removed: u32,
        lines: Vec<ChangeLine>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<FileChange>,
    },
    Output {
        text: String,
    },
    Mcp {
        server: String,
        tool: String,
        input: String,
        output: String,
        error: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<u64>,
    },
    Question {
        questions: Vec<ChatQuestion>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        answers: Vec<String>,
    },
    Plan {
        text: String,
    },
    Agent {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
        steps: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doing: Option<ChatStep>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        said: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<ChatChild>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<ChangeLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatHelper {
    pub id: String,
    pub name: String,
    pub task: String,
    pub steps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<ChatStep>,
    pub said: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatChild {
    pub id: String,
    pub name: String,
    pub model: String,
    pub state: ToolState,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatSource {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatStep {
    pub kind: ToolKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangeLine {
    pub sign: ChangeSign,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ChangeSign {
    Same,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatQuestion {
    pub question: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub header: String,
    pub options: Vec<ChatOption>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatAsk {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    pub body: AskBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AskBody {
    Terminal,
    Permission {
        tool: Box<ChatTool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        always: Option<AskAlways>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        helper: String,
    },
    Question {
        questions: Vec<ChatQuestion>,
    },
    Plan {
        text: String,
        choices: Vec<PlanChoice>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PlanChoice {
    Go,
    Ask,
    Edits,
    Auto,
    Alone,
    Helpers,
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AskAlways {
    Rule { text: String, session: bool },
    Mode { mode: ChatMode, session: bool },
}

#[cfg(feature = "host")]
impl AskAlways {
    fn rule(text: String, session: bool) -> Option<Self> {
        // A tool preview may have been clipped at a UTF-8 boundary. A reusable
        // permission needs the entire subject.
        (!text.trim().is_empty()
            && text.len() <= MOST_TARGET - 4
            && !text.contains(char::is_control))
        .then_some(Self::Rule { text, session })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ChatAnswer {
    Allow,
    Always,
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Answers {
        answers: Vec<Vec<String>>,
    },
    Plan {
        choice: PlanChoice,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatQueued {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<ChatMention>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<ChatMention>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<ChatPicture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ChatFile>,
    #[serde(skip)]
    pub said: String,
    #[serde(skip)]
    pub(crate) literal: bool,
    #[serde(skip)]
    pub pictured: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<ChatPerson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<ChatGiven>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ChatGiven {
    Step,
    Turn,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPicture {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub width: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatRelay {
    pub person: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent_label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatFile {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatSentFile {
    pub name: String,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatCommand {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<ChatControl>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatControl {
    Model,
    Usage,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatSetting {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub kind: ChatSettingKind,
    pub value: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatSettingKind {
    Toggle,
    Choice,
    Text,
    Number,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatTask {
    pub text: String,
    pub state: TaskState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Pending,
    Working,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPeer {
    pub terminal: String,
    pub name: String,
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatMention {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPerson {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatFacts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ChatMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ChatContext>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<crate::agents::UsageLimit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<ChatCredits>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub background: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatCredits {
    pub used: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<u8>,
    pub level: crate::agents::UsageLevel,
}

#[cfg(feature = "host")]
impl ChatCredits {
    pub(super) fn of(used: f64, limit: Option<f64>) -> Self {
        let (share, level) = limit.map_or((None, crate::agents::UsageLevel::Normal), |limit| {
            let (share, level) = filled(used, limit);
            (Some(share), level)
        });
        Self {
            used,
            limit,
            share,
            level,
        }
    }
}

const fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatContext {
    pub tokens: u64,
    pub window: u64,
    pub used: u8,
    pub level: crate::agents::UsageLevel,
}

#[cfg(feature = "host")]
impl ChatContext {
    pub(super) fn of(tokens: u64, window: u64) -> Self {
        let (used, level) = filled(tokens as f64, window as f64);
        Self {
            tokens,
            window,
            used,
            level,
        }
    }
}

#[cfg(feature = "host")]
fn filled(part: f64, whole: f64) -> (u8, crate::agents::UsageLevel) {
    use crate::agents::UsageLevel;

    if !whole.is_finite() || whole <= 0.0 {
        return (0, UsageLevel::Normal);
    }
    let part = part.clamp(0.0, whole) * 100.0;
    let level = if part > whole * 85.0 {
        UsageLevel::Reached
    } else if part >= whole * 65.0 {
        UsageLevel::Near
    } else {
        UsageLevel::Normal
    };
    ((part / whole).round() as u8, level)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatMode {
    Ask,
    Edits,
    Plan,
    Auto,
    Rules,
    Unrestricted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum ChatRequest {
    Send {
        destination: String,
        id: String,
        text: String,
        #[serde(rename = "promptFor", default, skip_serializing_if = "Option::is_none")]
        prompt_for: Option<crate::agents::Agent>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<ChatSentFile>,
    },
    HandOff {
        destination: String,
        terminal: String,
    },
    Unqueue {
        id: String,
    },
    Answer {
        ask: String,
        answer: ChatAnswer,
    },
    Stop {
        destination: String,
        revision: u64,
    },
    Settings {
        destination: String,
    },
    Set {
        destination: String,
        key: String,
        value: String,
    },
    Picture {
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        small: bool,
        #[serde(default)]
        offset: u64,
    },
}

impl ChatRequest {
    pub(crate) fn message_frame(
        destination: String,
        id: String,
        text: String,
        prompt_for: Option<crate::agents::Agent>,
        attached: &crate::terminal::Attached,
    ) -> Vec<u8> {
        use base64::Engine as _;
        let base64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let message = Self::Send {
            destination,
            id,
            text,
            prompt_for,
            pictures: attached
                .pictures
                .iter()
                .map(|picture| base64(&picture.bytes))
                .collect(),
            files: attached
                .files
                .iter()
                .map(|file| ChatSentFile {
                    name: file.name.clone(),
                    data: base64(&file.bytes),
                })
                .collect(),
        };
        serde_json::to_vec(&message).unwrap_or_default()
    }
}
