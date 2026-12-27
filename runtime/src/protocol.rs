//! The contract between the engine and its apps: commands, events and what they are made of.

use kodosi_protocol_derive::Checked;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{ids::parse_id, text::Text};

mod command;
mod event;
mod meetings;
mod people;
mod power;
mod reply;
mod session;
#[cfg(test)]
mod tests;
mod validate;

pub use command::{Command, CommandEnvelope};
pub use event::{Event, EventBody, control_answer};
pub use meetings::*;
pub use people::*;
pub use power::*;
pub use reply::{ErrorCause, Reply};
pub use session::*;

// Membership is a set. Reordering it during a refresh must not invalidate an owner's review.
pub(crate) fn same_participants(current: &[String], expected: &[String]) -> bool {
    current.len() == expected.len() && expected.iter().all(|person| current.contains(person))
}

pub const VERSION: u32 = 175;
pub const APPROVAL_WAIT: std::time::Duration = std::time::Duration::from_mins(5);
pub const APPROVAL_READ: std::time::Duration = std::time::Duration::from_secs(5);
pub(crate) const REPORT_NOTE_BYTES: usize = 1000;
pub(crate) const MARK_TEXT_BYTES: usize = 16 * 1024;

/// A private copy on the viewer's computer. A restored copy still needs the
/// original checkout and file version before the user can save it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(deny_unknown_fields)]
pub struct CodeDraft {
    #[check(directory)]
    pub root: String,
    #[check(bounded(crate::canvas::MOST_KEY))]
    pub path: String,
    #[check(text(128))]
    pub version: String,
    #[check(bounded(1024 * 1024))]
    pub text: String,
}

/// Where a person writes words that are not sent yet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(
    tag = "in",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DraftPlace {
    /// A conversation in the chat of a session.
    Chat {
        session_id: String,
        #[check(conversation_key)]
        conversation: String,
    },
    /// The message box under the terminal of a session.
    Terminal {
        session_id: String,
    },
    /// The bar over what people marked on a canvas.
    Marks {
        session_id: String,
        #[check(text(crate::canvas::MOST_KEY))]
        key: String,
    },
    Project {
        #[check(id)]
        project_id: String,
    },
    Dosi,
    /// The first words of a new session.
    Launcher,
}

impl DraftPlace {
    pub(crate) fn chat(session: Uuid, conversation: &str) -> Self {
        Self::Chat {
            session_id: session.to_string(),
            conversation: conversation.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width_pixels: u32,
    pub cell_height_pixels: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PushPlatform {
    Apns,
    Fcm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PushEnvironment {
    Development,
    Production,
}

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    specta::Type,
)]
#[serde(rename_all = "lowercase")]
pub enum Presence {
    #[default]
    Away,
    Idle,
    Here,
    Kodosi,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum AppLifecycle {
    Foreground,
    Background,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Talk {
    pub phase: TalkPhase,
    pub words: String,
    pub heard: bool,
    pub saying: String,
    pub low: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TalkPhase {
    #[default]
    Listening,
    Thinking,
    Speaking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum Cue {
    Sound,
    Banner,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    App,
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalOutcome {
    Allowed,
    Refused,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderList {
    pub path: String,
    pub parent: Option<String>,
    pub home: String,
    pub folders: Vec<String>,
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionDetail {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// How it shows there, when it has a chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<crate::agents::SessionFace>,
}

impl SessionDetail {
    pub(crate) const MOST_CHARS: usize = 512;

    #[cfg(feature = "host")]
    pub(crate) fn of(entry: &SessionEntry) -> Self {
        let folder = |folder: &Option<String>| {
            let folder = folder.clone();
            folder.filter(|folder| crate::paths::is_folder(folder))
        };
        let words = entry.activity.as_deref();
        Self {
            session_id: entry.id.clone(),
            working_dir: folder(&entry.working_dir),
            repository_dir: folder(&entry.repository_dir),
            summary: words.and_then(|words| crate::text::display_text(words, Self::MOST_CHARS)),
            program: entry.program.clone(),
            face: entry.face,
        }
    }

    pub(crate) fn is_valid(&self) -> bool {
        parse_id(&self.session_id).is_ok()
            && self
                .working_dir
                .as_deref()
                .is_none_or(crate::paths::is_folder)
            && self
                .repository_dir
                .as_deref()
                .is_none_or(crate::paths::is_folder)
            && self
                .summary
                .as_deref()
                .is_none_or(|summary| crate::text::is_display_text(summary, Self::MOST_CHARS))
            && self
                .program
                .as_deref()
                .is_none_or(crate::agents::is_agent_name)
    }
}

pub fn answer_time(operation: &str) -> std::time::Duration {
    match operation {
        "auth.login.start" => crate::network::SIGN_IN_LIFE + std::time::Duration::from_mins(1),
        "auth.deleteAccount" => crate::network::DELETION_LIFE + std::time::Duration::from_mins(1),
        "project.act" => crate::network::WAY + std::time::Duration::from_mins(1),
        "canvas.browser" | "canvas.document" | "canvas.desktop" => {
            std::time::Duration::from_mins(3)
        }
        "canvas.attach" | "canvas.mark" | "dosi.send" => {
            message_wait(crate::files::MOST_FILE_BYTES) + std::time::Duration::from_mins(1)
        }
        "session.paste" => {
            message_wait(crate::files::MOST_PASTED_FILES * crate::files::MOST_FILE_BYTES)
                + std::time::Duration::from_mins(1)
        }
        "chat.send" => {
            message_wait(2 * crate::files::MOST_MESSAGE_BYTES) + std::time::Duration::from_mins(1)
        }
        "chat.picture" => message_wait(crate::files::MOST_FILE_BYTES),
        _ => std::time::Duration::from_secs(30),
    }
}

pub fn message_wait(bytes: usize) -> std::time::Duration {
    const SLOWEST_UPLOAD: u64 = 64 * 1024;
    std::time::Duration::from_secs(20)
        + std::time::Duration::from_millis(bytes as u64 * 1000 / SLOWEST_UPLOAD)
}

pub fn answers(operation: &str) -> bool {
    !matches!(
        operation,
        "pipe.close" | "notes.send" | "speech.feed" | "draft.save" | "draft.append"
    )
}

/// Whether an operation only renews what is shown. Kodosi tries again by itself when it fails.
pub fn only_renews(operation: &str) -> bool {
    matches!(
        operation,
        "session.list" | "project.list" | "devices.refresh" | "friends.refresh" | "chat.picture"
    )
}

/// The first word of an operation.
pub(crate) fn area(operation: &str) -> &str {
    operation.split('.').next().unwrap_or(operation)
}

/// Whether an event of this kind answers a command.
pub fn is_final(kind: &str) -> bool {
    kind.starts_with("command.")
}

/// What an event says to the one who asked, if it answers this request.
pub fn answer(event: &Value, request: &str) -> Option<std::result::Result<Value, String>> {
    if event["requestId"] != request {
        return None;
    }
    match event["type"].as_str()? {
        "command.done" | "command.result" => Some(Ok(event.clone())),
        "command.error" => Some(Err(serde_json::from_value::<Text>(
            event["message"].clone(),
        )
        .map_or_else(
            |_| text!("That did not work.").to_string(),
            |text| text.to_string(),
        ))),
        _ => None,
    }
}
