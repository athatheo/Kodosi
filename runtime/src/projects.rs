//! What stands in a project, and what a person can do there, before it is encrypted.

use serde::{Deserialize, Serialize};
use specta::Type;

pub(crate) mod crypto;
pub(crate) mod providers;

const MAX_TITLE_BYTES: usize = 256;
const MAX_TEXT_BYTES: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    Read {
        #[serde(default)]
        before: Option<u64>,
    },
    Post {
        text: String,
        #[serde(default)]
        terminal_id: Option<String>,
        #[serde(default)]
        agent: Option<String>,
        /// These are the unsent words of the project's box. They leave the draft when they are in the
        /// project. Until then the next words of the box are kept below them.
        #[serde(default)]
        drafted: bool,
    },
    DeleteMessage {
        message_id: String,
    },
    ClearConversation,
    CreateTask {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        repository_ids: Vec<String>,
        #[serde(default)]
        terminal_id: Option<String>,
        #[serde(default)]
        issue_repository_id: Option<String>,
    },
    /// Makes a task out of the message at this position.
    TaskFromMessage {
        position: u64,
    },
    UpdateTask {
        task_id: String,
        change: TaskChange,
        #[serde(default)]
        note: Option<String>,
        #[serde(default)]
        terminal_id: Option<String>,
    },
    AddRepository {
        url: String,
        #[serde(default)]
        provider: Option<String>,
    },
    Issues {
        repository_id: String,
    },
    ImportIssue {
        repository_id: String,
        number: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TaskChange {
    Claim,
    Release,
    Close,
    Reopen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub position: u64,
    pub author_id: String,
    pub author_name: String,
    pub agent: Option<String>,
    pub terminal_id: Option<String>,
    pub text: String,
    pub deleted: bool,
    pub created_at: String,
}

impl Message {
    /// Whether the person wrote it, and not an agent for them.
    pub(crate) fn is_by(&self, user: &str) -> bool {
        self.agent.is_none() && self.author_id == user
    }

    /// The title and the description of a task that comes from it. The title is its first line with words.
    pub(crate) fn as_task(&self) -> (String, String) {
        let mut lines = self.text.lines().map(str::trim);
        let line = lines.find(|line| !line.is_empty()).unwrap_or_default();
        let mut title = line.chars().take(120).collect();
        clip(&mut title, MAX_TITLE_BYTES);
        let author = self.agent.as_ref().unwrap_or(&self.author_name);
        let text = self.text.as_str();
        let mut description = text!("From {author}: {text}", author = author, text = text)
            .in_language(crate::text::language());
        clip(&mut description, MAX_TEXT_BYTES);
        (title, description)
    }
}

fn clip(words: &mut String, bytes: usize) {
    words.truncate(words.floor_char_boundary(bytes));
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub version: u64,
    pub title: String,
    pub description: String,
    pub closed: bool,
    pub assigned_to: Option<String>,
    pub assigned_name: Option<String>,
    pub terminal_id: Option<String>,
    pub repository_ids: Vec<String>,
    pub note: Option<String>,
    pub issue: Option<Issue>,
}

impl Task {
    pub(crate) fn claim(
        &mut self,
        user_id: &str,
        name: String,
        terminal_id: Option<String>,
        live: impl Fn(&str) -> bool,
    ) -> Result<(), crate::text::Text> {
        if self.closed {
            return Err(text!(
                "This task is done. Open it again before you take it."
            ));
        }
        match &self.assigned_to {
            Some(holder) if holder != user_id => {
                return Err(self.assigned_name.as_deref().map_or_else(
                    || {
                        text!(
                            "Another member has this task. Take another task, or ask them to release it."
                        )
                    },
                    |name| {
                        text!(
                            "{name} has this task. Take another task, or ask them to release it.",
                            name = name
                        )
                    },
                ));
            }
            Some(_)
                if self.terminal_id != terminal_id
                    && self.terminal_id.as_deref().is_some_and(live) =>
            {
                return Err(text!(
                    "You have this task in another session. Release it there first."
                ));
            }
            _ => {}
        }
        self.assigned_to = Some(user_id.to_owned());
        self.assigned_name = Some(name);
        self.terminal_id = terminal_id;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub id: String,
    pub name: String,
    pub url: String,
    pub host: String,
    pub owner: String,
    pub repository: String,
    pub provider: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub repository_id: String,
    pub number: u64,
    pub title: String,
    pub body: String,
    pub url: String,
    pub closed: bool,
    pub assignees: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub project_id: String,
    pub messages: Vec<Message>,
    pub replacements: Vec<Message>,
    pub cleared_position: u64,
    pub last_message_purge_sequence: u64,
    pub tasks: Vec<Task>,
    pub repositories: Vec<Repository>,
    pub sequence: u64,
    pub has_older: bool,
    pub history_trimmed: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Payload {
    Message {
        text: String,
        #[serde(rename = "authorName")]
        author_name: String,
        agent: Option<String>,
        #[serde(rename = "terminalId")]
        terminal_id: Option<String>,
    },
    DeletedMessage {
        agent: Option<String>,
    },
    Task {
        task: Task,
    },
    Repository {
        repository: Repository,
    },
    Dosi {
        record: crate::dosi::DosiRecord,
    },
    DosiInstructions {
        text: Option<String>,
    },
    DosiMemory {
        text: Option<String>,
    },
    Speech {
        settings: crate::speech::Settings,
    },
    Note {
        unit: String,
        data: String,
    },
}

impl Payload {
    /// How the server files it.
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Message { .. } | Self::DeletedMessage { .. } | Self::Dosi { .. } => "message",
            Self::Task { .. }
            | Self::DosiInstructions { .. }
            | Self::DosiMemory { .. }
            | Self::Speech { .. }
            | Self::Note { .. } => "task",
            Self::Repository { .. } => "repository",
        }
    }
}

impl Action {
    pub(crate) fn validate(&self) -> crate::Result<()> {
        let text = |value: &str, maximum: usize| {
            (!value.trim().is_empty() && value.len() <= maximum && !value.contains('\0'))
                .ok_or_else(|| crate::Error::Refused(text!("The text is empty or too long.")))
        };
        match self {
            Self::Post {
                text: value,
                agent,
                terminal_id,
                ..
            } => {
                text(value, MAX_TEXT_BYTES)?;
                if let Some(agent) = agent {
                    text(agent, 128)?;
                }
                if let Some(id) = terminal_id {
                    crate::ids::parse_id(id)?;
                }
            }
            Self::CreateTask {
                title,
                description,
                repository_ids,
                terminal_id,
                issue_repository_id,
            } => {
                text(title, MAX_TITLE_BYTES)?;
                if description.len() > MAX_TEXT_BYTES || repository_ids.len() > 64 {
                    return Err(crate::Error::Refused(text!("Task details are too long.")));
                }
                for id in repository_ids
                    .iter()
                    .chain(terminal_id)
                    .chain(issue_repository_id)
                {
                    crate::ids::parse_id(id)?;
                }
            }
            Self::UpdateTask {
                task_id,
                note,
                terminal_id,
                ..
            } => {
                crate::ids::parse_id(task_id)?;
                if let Some(note) = note {
                    text(note, MAX_TEXT_BYTES)?;
                }
                if let Some(id) = terminal_id {
                    crate::ids::parse_id(id)?;
                }
            }
            Self::AddRepository { url, provider } => {
                text(url, 2048)?;
                if provider
                    .as_deref()
                    .is_some_and(|p| !matches!(p, "github" | "gitea"))
                {
                    return Err(crate::Error::Refused(text!("Choose GitHub or Gitea.")));
                }
            }
            Self::Issues { repository_id } | Self::ImportIssue { repository_id, .. } => {
                crate::ids::parse_id(repository_id)?;
            }
            Self::DeleteMessage { message_id } => {
                crate::ids::parse_id(message_id)?;
            }
            Self::Read { .. } | Self::ClearConversation | Self::TaskFromMessage { .. } => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
