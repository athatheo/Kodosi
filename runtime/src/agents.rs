//! The coding agents that Kodosi knows, as the apps see them. What a computer does with them is in
//! `host`.

mod answer;
#[cfg(feature = "host")]
mod host;
mod live;

pub(crate) use answer::{Said, Spoken, last_words, no_answer};
#[cfg(feature = "host")]
pub use host::*;
pub(crate) use live::live_of;
pub use live::{AgentLive, AgentSettings};

use serde::{Deserialize, Serialize};

use crate::text::Text;

/// How a session shows: as its terminal, or as the chat with its agent.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type,
)]
#[serde(rename_all = "lowercase")]
pub enum SessionFace {
    #[default]
    Terminal,
    Chat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
    Copilot,
    Cursor,
    Opencode,
    Antigravity,
}

impl Agent {
    pub const ALL: [Self; 6] = [
        Self::Claude,
        Self::Codex,
        Self::Copilot,
        Self::Cursor,
        Self::Opencode,
        Self::Antigravity,
    ];

    /// The ones that Dosi can run on.
    pub const FOR_DOSI: [Self; 3] = [Self::Claude, Self::Codex, Self::Copilot];

    /// Its name in Kodosi, its program, and its name for people.
    const fn names(self) -> [&'static str; 3] {
        match self {
            Self::Claude => ["claude", "claude", "Claude Code"],
            Self::Codex => ["codex", "codex", "Codex"],
            Self::Copilot => ["copilot", "copilot", "Copilot CLI"],
            Self::Cursor => ["cursor", "cursor-agent", "Cursor"],
            Self::Opencode => ["opencode", "opencode", "OpenCode"],
            Self::Antigravity => ["antigravity", "agy", "Antigravity CLI"],
        }
    }

    pub const fn name(self) -> &'static str {
        self.names()[0]
    }

    pub const fn program(self) -> &'static str {
        self.names()[1]
    }

    pub const fn label(self) -> &'static str {
        self.names()[2]
    }

    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.name() == name)
    }
}

pub(crate) fn is_agent_name(name: &str) -> bool {
    Agent::named(name).is_some()
}

/// What somebody who looks at the agents of a computer wants to see beside which there are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AgentsLook {
    /// Dosi's settings and the models of the agent it uses on this computer.
    pub dosi: bool,
    /// The models of these agents.
    pub models: Vec<Agent>,
    /// The plans of the accounts of these agents.
    pub plans: Vec<Agent>,
    /// All plans, read again while somebody looks.
    pub usage: bool,
    /// Which agents have a newer version.
    pub updates: bool,
    /// The person asks for it now: what was read before does not count, and the answer waits for it.
    pub asked: bool,
}

/// The agents of a computer, as an app shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentsShown {
    /// Another one stands for something new.
    pub revision: u64,
    pub agents: Vec<AgentInfo>,
    pub choice: AgentChoice,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dosi: Option<AgentChoice>,
    pub checks_updates: bool,
    /// The person's own shell finds the `kodosi` command.
    pub finds_kodosi: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub agent: Agent,
    pub program: String,
    pub installed: bool,
    pub accounts: Vec<AccountInfo>,
    /// The command that installs it.
    pub install: String,
    pub adds_accounts: bool,
    pub reports_usage: bool,
    pub permissions: Vec<Permissions>,
    pub outputs: Vec<Output>,
    pub default_permissions: Permissions,
    pub default_output: Output,
    pub fast: bool,
    pub chat: bool,
    pub own_chat: bool,
    pub dosi: bool,
    /// What it offers, when the look wants that and the agent said so.
    pub models: Option<AgentModels>,
    /// It is asked for its models.
    pub models_pending: bool,
    /// Its versions, once they were compared.
    pub update: Option<AgentUpdate>,
    /// An install or update that runs, or that failed.
    pub task: Option<AgentTask>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    #[serde(flatten)]
    pub account: AgentAccount,
    pub usage: Option<PlanUsage>,
    /// Its plan was not read yet.
    pub usage_pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccount {
    pub name: String,
    /// Its name as a person reads it, without the agent's name in front.
    pub title: crate::text::Text,
    pub command: String,
    pub identity: Option<String>,
    pub folder: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum AgentTaskKind {
    Install,
    Update,
}

/// It runs as long as it has no failure. One that ended well is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentTask {
    pub kind: AgentTaskKind,
    pub failure: Option<AgentTaskFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentTaskFailure {
    pub message: crate::text::Text,
    /// What the person can run in a session to see more.
    pub command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdate {
    pub installed_version: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub can_update: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "host", derive(clap::ValueEnum))]
#[serde(rename_all = "lowercase")]
pub enum Permissions {
    Ask,
    Auto,
    Unrestricted,
}

impl Permissions {
    pub const ALL: [Self; 3] = [Self::Ask, Self::Auto, Self::Unrestricted];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Auto => "auto",
            Self::Unrestricted => "unrestricted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "host", derive(clap::ValueEnum))]
#[serde(rename_all = "lowercase")]
pub enum Output {
    Quiet,
    Standard,
    Detailed,
}

impl Output {
    pub const ALL: [Self; 3] = [Self::Quiet, Self::Standard, Self::Detailed];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Standard => "standard",
            Self::Detailed => "detailed",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentModels {
    pub models: Vec<AgentModel>,
    /// The efforts without a chosen model.
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentModel {
    pub id: String,
    pub label: String,
    pub efforts: Vec<String>,
    pub contexts: Vec<ModelContext>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelContext {
    pub id: String,
    pub label: String,
    pub costs_more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentChoice {
    pub agent: Option<Agent>,
    pub picks: Vec<AgentPick>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentPick {
    pub agent: Agent,
    pub account: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub permissions: Option<Permissions>,
    #[serde(default)]
    pub output: Option<Output>,
    #[serde(default)]
    pub fast: bool,
    #[serde(default)]
    pub chat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentStart {
    pub agent: Agent,
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub permissions: Option<Permissions>,
    #[serde(default)]
    pub output: Option<Output>,
    #[serde(default)]
    pub fast: Option<bool>,
    #[serde(default)]
    pub chat: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AgentChoiceChange {
    Tab { agent: Option<Agent> },
    Pick(AgentPick),
    View { chat: bool },
}

/// How much of its plan an account used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PlanUsage {
    pub limits: Vec<UsageLimit>,
    pub read_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageLimit {
    pub minutes: Option<u32>,
    pub scope: Option<String>,
    pub model: Option<String>,
    pub used: u8,
    pub level: UsageLevel,
    pub resets_at_ms: Option<u64>,
    /// How long it counts, in short, such as "week".
    pub period: Text,
    /// The same with what it counts, such as "Opus · week".
    pub window: Text,
    /// All of it in words, such as "Opus, this week: 45% used".
    pub spoken: Text,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, specta::Type,
)]
#[serde(rename_all = "lowercase")]
pub enum UsageLevel {
    Normal,
    Near,
    Reached,
}
