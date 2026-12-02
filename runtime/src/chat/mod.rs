//! Structured chat view of a session's coding agent.
//!
//! Agents report events through their own link interfaces; the chat never scrapes terminal output.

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
mod http;
#[cfg(feature = "host")]
mod link;
#[cfg(feature = "host")]
mod mention;
#[cfg(feature = "host")]
mod pictures;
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
pub(crate) use copilot::EXTENSION as COPILOT_EXTENSION;
#[cfg(feature = "host")]
pub(crate) use link::{Links, SessionChat, report_shown};
#[cfg(feature = "host")]
pub(crate) use mention::Peer;
#[cfg(feature = "host")]
pub(crate) use room::ChatHandle;
pub(crate) use transcript::transcript;

/// Env var with the Unix socket path where the agents of sessions report chat events.
#[cfg(feature = "host")]
pub(crate) const LINK_VARIABLE: &str = "KODOSI_AGENT_LINK";
/// Env var with the Windows named pipe path used by Node-based agent links.
#[cfg(feature = "host")]
pub(crate) const PIPE_VARIABLE: &str = "KODOSI_AGENT_PIPE";
/// Env var with the per-session Codex app-server address.
#[cfg(feature = "host")]
pub(crate) const CODEX_VARIABLE: &str = "KODOSI_CODEX_SERVER";

pub const CHAT_PIPE: &str = "chat";
/// The bytes of a message's id, which its chat keeps for a while once it took the message.
pub const MOST_MESSAGE_ID: usize = 64;

/// Whether `id` can name a message.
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

/// Host sends a `Snapshot` on attach, then sequential `Update` frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatFrame {
    Snapshot(Box<ChatSnapshot>),
    Update(ChatUpdate),
    /// Whether the chat took the message `id` of the viewer that gets this frame, or why not.
    /// The runtime of the viewer answers the app's `chat.send` with it, so no app gets it.
    #[serde(rename_all = "camelCase")]
    Sent {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refusal: Option<crate::text::Text>,
    },
    /// A part of the picture that the viewer that gets this frame asked for with
    /// `ChatRequest::Picture`, from `offset` of its `total` bytes; `total` is 0 when the chat no
    /// longer keeps the picture. The runtime of the viewer keeps the picture, so no app gets it.
    #[serde(rename_all = "camelCase")]
    Picture {
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        small: bool,
        offset: u64,
        total: u64,
        /// The part's bytes in base64.
        data: String,
    },
}

/// The longer side of the small copy of a picture, which a view shows in place of the picture
/// until a person opens it.
pub const SMALL_PICTURE_SIDE: u32 = 640;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatSnapshot {
    pub revision: u64,
    pub state: ChatState,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum ChatChange {
    /// Appends a new item or replaces an existing item with the same `id` in place.
    Item {
        item: ChatItem,
    },
    /// Appends a streaming text delta to an existing text item.
    Text {
        id: String,
        text: String,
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
    /// The agent's slash commands, whole.
    Commands {
        commands: Vec<ChatCommand>,
    },
    /// The agent's own settings, whole.
    Settings {
        settings: Vec<ChatSetting>,
    },
    /// The agents that this session's agent can reach, whole.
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
    /// Clears `items`, `asks`, and `tasks` for a new conversation while keeping `queued`,
    /// `commands`, `settings`, `peers`, `facts`, and `state`.
    Reset,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ChatState {
    /// No agent is currently linked to this session.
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
    Writing,
    Tool { item: String },
    Compacting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatItem {
    pub id: String,
    /// Unix timestamp in milliseconds from the host's clock.
    pub at: u64,
    pub body: ChatBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatBody {
    Person {
        /// The person's own words, without the lines that Kodosi added for the agent.
        text: String,
        /// Sender when submitted from chat; `None` if typed directly in the terminal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<ChatPerson>,
        /// The agents of other sessions that the words name with `@`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<ChatMention>,
        /// The agent whose work the person handed to this one with this message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handoff: Option<ChatMention>,
        /// The pictures that came with the words.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<ChatPicture>,
        /// The other files that came with the words.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<ChatFile>,
    },
    Text {
        text: String,
        /// True while the agent is still streaming this message.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        live: bool,
    },
    Tool {
        tool: Box<ChatTool>,
    },
    /// Pictures that the agent made or showed for the people of the chat, such as one that it drew,
    /// apart from those that it only looked at.
    Pictures {
        pictures: Vec<ChatPicture>,
        /// What the agent said that they show, such as the prompt that it drew them from.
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
    /// The agent compacted its conversation to free up context.
    Compacted,
    /// The agent is signed out and signs in through its own flow in its terminal.
    SignedOut,
    /// What the agent says happened while the person was away.
    Recap { text: String },
    /// The agent could not continue. `error` is the agent's word for the cause; `text` is
    /// optional detail.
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
    /// Short subject (command, file, search pattern, or URL). Files under the agent's folder use
    /// their basename; files outside use a `~`-relative or full path.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<ToolDetail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// The pictures that the call gave the agent, such as a screenshot that it looked at, which a
    /// view shows small once a person opens the call.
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
    /// The agent is still streaming the tool call arguments.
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
        /// True if the command continues running after the tool call returned.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        background: bool,
    },
    Change {
        path: String,
        added: u32,
        removed: u32,
        lines: Vec<ChangeLine>,
    },
    Output {
        text: String,
    },
    Question {
        questions: Vec<ChatQuestion>,
        /// User answers, aligned by index with `questions`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        answers: Vec<String>,
    },
    Plan {
        text: String,
    },
    Agent {
        /// Subagent type or display name reported by the agent.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
        steps: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doing: Option<ChatStep>,
        /// Truncated prefix of the subagent's latest message.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        said: String,
    },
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// An open prompt from the agent. Shown in both the terminal and chat; the first answer wins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatAsk {
    pub id: String,
    /// `ChatItem::id` of the waiting tool call, if it has a top-level item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    pub body: AskBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AskBody {
    Permission {
        tool: Box<ChatTool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        always: Option<AskAlways>,
        /// Task description of the requesting subagent; empty for the main agent.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        helper: String,
    },
    Question {
        questions: Vec<ChatQuestion>,
    },
    Plan {
        text: String,
        /// Available next actions, with the agent's recommended option first.
        choices: Vec<PlanChoice>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PlanChoice {
    /// Execute the plan using the session's current permission settings.
    Go,
    /// Execute the plan, asking before each change.
    Ask,
    /// Execute the plan, auto-approving file edits.
    Edits,
    /// Execute the plan, letting the agent's safety classifier approve calls.
    Auto,
    /// Execute the plan autonomously without asking for approval.
    Alone,
    /// Execute the plan autonomously in parallel using subagents.
    Helpers,
    /// Exit plan mode without executing the plan.
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AskAlways {
    /// Allows calls matching `tool` and `text` from now on.
    Rule { tool: String, text: String },
    /// Switches to `mode` for the rest of the session.
    Mode { mode: ChatMode },
    /// Grants the agent access to an additional directory.
    Folder { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ChatAnswer {
    Allow,
    Always,
    /// With `text`, sends feedback so the agent can adjust and continue; without, stops the turn.
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// One list per question (in order): selected option labels or a single custom text entry.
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
    /// The person's own words.
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<ChatMention>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<ChatMention>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<ChatPicture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ChatFile>,
    /// The whole message that the agent gets: the words and the lines that Kodosi adds.
    #[serde(skip)]
    pub said: String,
    /// The files of `pictures` on the session's computer, for an agent that sees pictures. The
    /// lines of `said` name the other files.
    #[serde(skip)]
    pub pictured: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<ChatPerson>,
    /// Error from the agent if delivery was refused. The message waits until the user sends
    /// another message, unqueues it, or types in the terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The command needs the agent's terminal: the agent shows it there, where a person finishes
    /// it, or only the terminal has it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    /// The agent has this message, so it can no longer be removed, and when it reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<ChatGiven>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ChatGiven {
    /// The turn that runs reads it before its next step.
    Step,
    /// The agent keeps it for its next turn, which starts when the one that runs ends, or its
    /// terminal shows the command.
    Turn,
}

/// A picture of the chat, which the session's computer keeps under a name from its content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPicture {
    /// The name of its file there; empty for a picture whose bytes the chat never got, such as one
    /// in a format that Kodosi does not read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Its upright size in pixels, so that a view keeps its room before it comes; 0 when unknown.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub width: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub height: u32,
}

/// A file other than a picture that came with a person's message, saved on the session's
/// computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatFile {
    /// The name of its file there.
    pub name: String,
}

/// A file of a message as the pipe of a chat carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatSentFile {
    pub name: String,
    /// Its bytes in base64.
    pub data: String,
}

/// A slash command of the agent, as its own menu lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatCommand {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The control of the chat that does what the command does, in place of the agent's own view
    /// in its terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<ChatControl>,
    /// The command shows its own view in the agent's terminal, where a person uses it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatControl {
    /// The agent's model, effort and fast mode.
    Model,
    /// The limits of the agent's plan, its context and the cost of the conversation.
    Usage,
    /// The agent's own settings.
    Settings,
}

/// A setting of the agent, as its own settings view lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatSetting {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub kind: ChatSettingKind,
    /// The value as words: `true` or `false` for a toggle, the digits of a number.
    pub value: String,
    /// The values that a choice takes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Only the agent's own view or the policy of an organization changes the setting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Why the agent did not take the last change, in its words.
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

/// The agent of another session that this session's agent can reach, which a person names with
/// `@` or hands the work of to this agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPeer {
    pub terminal: String,
    pub name: String,
    /// The agent's kind, such as `claude`.
    pub agent: String,
    /// Where it works: its computer when that is another one, else the name of its folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
}

/// An agent of another session, as a message named it to this session's agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatMention {
    /// The name of its session.
    pub name: String,
    /// The agent's kind, such as `claude`, when Kodosi knows it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
}

/// A chat participant, identified by account ID or (when unauthenticated) by viewer ID.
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
    pub version: Option<String>,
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
    /// Estimated conversation cost in USD.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// The AI credits of the conversation, for an agent that bills by them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<ChatCredits>,
    /// Running background command count.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub background: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatCredits {
    pub used: f64,
    /// The most that the person lets the conversation use. The agent checks it after each model
    /// call, so one call can go past it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    /// The share of the limit that the conversation used, in percent, at most all of it.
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

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde gives the field by reference"
)]
const fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatContext {
    pub tokens: u64,
    pub window: u64,
    /// The share of the window that the tokens fill, in percent.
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

/// How much of `whole` the `part` fills, in percent, and how near its end that is: a
/// conversation nears the end of its window, or of the limit of its credits, from 65% and reaches
/// it past 85%, where agents start to compact a context window.
#[cfg(feature = "host")]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the share is clamped to 0 through 100 first"
)]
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
    /// Prompt before file edits and shell commands.
    Ask,
    /// Auto-approve file edits; prompt before shell commands.
    Edits,
    /// Read-only planning mode.
    Plan,
    /// Let the agent's own safety check decide which calls to approve.
    Auto,
    /// Allow only rule-matched calls and deny everything else without prompting.
    Rules,
    /// Run all calls without prompting.
    Unrestricted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum ChatRequest {
    /// Queues a message while the agent is busy. Oversized messages are truncated in the middle
    /// so pasted logs keep both the start and the trailing prompt. Each peer that the words name
    /// with `@` gets a line after them that tells the agent who it is and how to message it.
    /// The words may be empty when pictures or files come with them.
    /// The chat answers the viewer with `ChatFrame::Sent` of the same `id`, which the app of the
    /// message chose. It takes a message whose id it took lately only once.
    Send {
        id: String,
        text: String,
        /// Each picture's bytes in base64: PNG, JPEG, GIF or WebP. With `files`, up to
        /// `MOST_MESSAGE_FILES` of `MOST_MESSAGE_BYTES` together.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<ChatSentFile>,
    },
    /// Hands this agent the work of a peer's agent, which gets no message.
    HandOff {
        terminal: String,
    },
    Unqueue {
        id: String,
    },
    Answer {
        ask: String,
        answer: ChatAnswer,
    },
    Stop,
    /// Asks the agent for its own settings.
    Settings,
    /// Changes one of the agent's settings to `value`, in the words of `ChatSetting::value`.
    Set {
        key: String,
        value: String,
    },
    /// Asks for the bytes of the chat's picture `name` from `offset`, or for its small copy. The
    /// chat answers this viewer alone with a `ChatFrame::Picture`.
    Picture {
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        small: bool,
        #[serde(default)]
        offset: u64,
    },
}

impl ChatRequest {
    /// The message `id` of `text` with what is `attached`, as the pipe of a chat carries it.
    pub(crate) fn message_frame(
        id: String,
        text: String,
        attached: &crate::terminal::Attached,
    ) -> Vec<u8> {
        use base64::Engine as _;
        let base64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let message = Self::Send {
            id,
            text,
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
