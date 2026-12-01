#[cfg(feature = "host")]
mod catalog;
#[cfg(feature = "host")]
mod codex;
#[cfg(feature = "host")]
mod config;
#[cfg(feature = "host")]
mod decode;
#[cfg(feature = "host")]
mod history;
#[cfg(feature = "host")]
mod page;
#[cfg(feature = "host")]
mod read;
#[cfg(feature = "host")]
mod resume;
#[cfg(feature = "host")]
mod storage;

#[cfg(feature = "host")]
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::agents::Agent;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "host", derive(clap::ValueEnum))]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Claude,
    Copilot,
}

impl Provider {
    pub const fn agent(self) -> Agent {
        match self {
            Self::Claude => Agent::Claude,
            Self::Copilot => Agent::Copilot,
        }
    }

    pub const fn executable(self) -> &'static str {
        self.agent().program()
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
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConversationListPage {
    pub items: Vec<ConversationRef>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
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
    pub next_before_byte: Option<u64>,
    pub source_file_bytes: u64,
    pub degraded_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFile {
    pub label: String,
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
    pub message: Option<String>,
}

#[cfg(feature = "host")]
pub async fn discover(
    state_root: &Path,
    provider: Provider,
    working_directory: &str,
    cursor: Option<&str>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationListPage, String> {
    let state_root = state_root.to_owned();
    let directory = storage::canonical_directory(working_directory)?;
    let cursor = cursor.map(str::to_owned);
    tokio::task::spawn_blocking(move || {
        catalog::discover(
            &state_root,
            provider,
            &directory,
            cursor.as_deref(),
            limit,
            max_bytes,
        )
    })
    .await
    .map_err(|error| format!("Conversation discovery failed: {error}"))?
}

#[cfg(feature = "host")]
pub async fn discover_history(
    state_root: &Path,
    provider: Provider,
    directory: Option<&str>,
    cursor: Option<&str>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationListPage, String> {
    if let Some(directory) = directory {
        return discover(state_root, provider, directory, cursor, limit, max_bytes).await;
    }
    let state_root = state_root.to_owned();
    let cursor = cursor.map(str::to_owned);
    tokio::task::spawn_blocking(move || {
        history::discover(&state_root, provider, cursor.as_deref(), limit, max_bytes)
    })
    .await
    .map_err(|error| format!("History discovery failed: {error}"))?
}

#[cfg(feature = "host")]
pub async fn read(
    state_root: &Path,
    provider: Provider,
    working_directory: &str,
    native_conversation_id: &str,
    before_byte: Option<u64>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationPage, String> {
    let state_root = state_root.to_owned();
    let directory = storage::canonical_directory(working_directory)?;
    let id = storage::conversation_id(native_conversation_id)?;
    tokio::task::spawn_blocking(move || {
        let file = storage::conversation_file(&state_root, provider, &directory, &id)?;
        read::page(file, provider, before_byte, limit, max_bytes)
    })
    .await
    .map_err(|error| format!("Conversation read failed: {error}"))?
}

#[cfg(feature = "host")]
pub async fn validate_resume(
    state_root: &Path,
    provider: Provider,
    working_directory: &str,
    native_conversation_id: &str,
) -> Result<PathBuf, String> {
    let state_root = state_root.to_owned();
    let directory = storage::canonical_directory(working_directory)?;
    let id = storage::conversation_id(native_conversation_id)?;
    tokio::task::spawn_blocking(move || {
        let file = storage::conversation_file(&state_root, provider, &directory, &id)?;
        resume::ensure_inactive(&state_root, provider, &directory, &id, file)?;
        Ok(directory)
    })
    .await
    .map_err(|error| format!("Resume validation failed: {error}"))?
}

#[cfg(feature = "host")]
pub async fn inspect(
    state_root: &Path,
    provider: Provider,
    working_directory: Option<&str>,
    executable: Option<PathBuf>,
) -> Result<ProviderInfo, String> {
    let state_root = state_root.to_owned();
    let directory = working_directory
        .map(storage::canonical_directory)
        .transpose()?;
    tokio::task::spawn_blocking(move || {
        config::inspect(&state_root, provider, directory.as_deref(), executable)
    })
    .await
    .map_err(|error| format!("Provider configuration inspection failed: {error}"))
}

#[cfg(feature = "host")]
pub fn state_root(home: &Path, provider: Provider) -> Result<PathBuf, String> {
    storage::provider_root(home, provider)
}

#[cfg(feature = "host")]
pub(crate) async fn shown_conversation(
    agent: Agent,
    root: PathBuf,
    group: u32,
    folder: Option<PathBuf>,
) -> Option<String> {
    tokio::task::spawn_blocking(move || match agent {
        Agent::Claude => resume::claude_conversation(&root, group),
        Agent::Codex => codex::conversation(&root, group, folder.as_deref()),
        Agent::Copilot => resume::copilot_conversation(&root, group),
        Agent::Cursor | Agent::Opencode | Agent::Antigravity => None,
    })
    .await
    .ok()
    .flatten()
}

/// The conversation that Claude Code's background holds in place of `conversation` now: the one
/// that it went on in when a person moved it there, as Claude Code marks at the end of
/// `conversation`, or `conversation` itself while a job of the background runs it.
#[cfg(feature = "host")]
pub(crate) async fn claude_background(
    root: PathBuf,
    folder: Option<PathBuf>,
    conversation: String,
) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        folder
            .and_then(|folder| resume::claude_continuation(&root, &folder, &conversation))
            .or_else(|| resume::claude_job(&root, &conversation).then_some(conversation))
    })
    .await
    .ok()
    .flatten()
}

#[cfg(all(test, feature = "host"))]
mod tests;
