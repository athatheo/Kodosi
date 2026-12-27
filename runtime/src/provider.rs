//! Kodosi has read-only access to the conversations the agent keeps.

#[cfg(feature = "host")]
mod host;

use serde::{Deserialize, Serialize};

use crate::{agents::Agent, text::Text};
#[cfg(feature = "host")]
pub(crate) use host::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "host", derive(clap::ValueEnum))]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Claude,
    Codex,
    Copilot,
}

impl Provider {
    pub const fn agent(self) -> Agent {
        match self {
            Self::Claude => Agent::Claude,
            Self::Codex => Agent::Codex,
            Self::Copilot => Agent::Copilot,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConversationIdentity {
    pub provider: Provider,
    pub native_conversation_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConversationRef {
    pub provider: Provider,
    pub native_conversation_id: String,
    pub working_directory: String,
    pub title: Option<String>,
    /// A session that continues the conversation can be called by its title.
    #[serde(default)]
    pub title_names: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConversationListPage {
    pub items: Vec<ConversationRef>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConversationEntry {
    pub role: String,
    pub content: String,
    pub tool_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConversationPage {
    pub entries: Vec<ConversationEntry>,
    /// Where the page before this one ends, in a word of the provider.
    pub next_before: Option<String>,
    pub source_file_bytes: Option<u64>,
    pub degraded_reason: Option<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFile {
    pub label: Text,
    pub path: String,
    pub exists: bool,
    pub editable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub provider: Provider,
    pub executable: Option<String>,
    pub files: Vec<ConfigFile>,
    pub message: Option<Text>,
}
