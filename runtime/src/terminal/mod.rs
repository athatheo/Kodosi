mod context;
#[cfg(feature = "host")]
mod emulator;
mod files;
mod picture;
mod remote;
#[cfg(feature = "host")]
mod session;
mod status;
mod subscribers;
mod title;
mod types;
mod validation;

use std::time::Duration;

use uuid::Uuid;

pub(crate) const TYPING: Duration = Duration::from_secs(3);
pub(crate) fn someone_typing() -> crate::text::Text {
    text!("Someone is typing in this terminal. Try again in a moment.")
}
pub(crate) fn agent_asks() -> crate::text::Text {
    text!("The agent in this session waits for a person's answer. Try again later.")
}
#[cfg(feature = "host")]
pub(crate) const NO_AGENT: &str = "No agent in this session reports its state, so it gets no messages. Type into it with kodosi session input.";

pub use context::{ContextPlace, PlaceKind, TerminalContext};
pub(crate) use files::{Attached, Paste, too_many_files};
pub use files::{
    MOST_FILE_BYTES, MOST_MESSAGE_BYTES, MOST_MESSAGE_FILES, MOST_PASTED_FILES, MOST_PASTED_PATHS,
    SentFile,
};
#[cfg(feature = "host")]
pub(crate) use files::{all_there, is_file_name, name_of, numbered, numbers};
#[cfg(feature = "host")]
pub(crate) use files::{files_root, keep as keep_file, kept as kept_file, paste_text};
#[cfg(test)]
pub(crate) use picture::fixtures as picture_fixtures;
pub use picture::{
    MOST_KEPT_PICTURE_BYTES, MOST_PICTURE_SIDE, PICTURE_HEAD_BYTES, PICTURE_QUALITY, Picture,
    picture_side,
};
pub(crate) use picture::{PictureFormat, is_picture_name, keep_within, mark_used};
#[cfg(feature = "host")]
pub(crate) use picture::{picture_part, pictures_root, read_picture, save as save_picture};
pub(crate) use remote::RemoteTerminal;
#[cfg(feature = "host")]
pub(crate) use session::{TerminalSession, pipe};
pub use status::{BlockedKind, ProgramState, ProgramStatus, Waiting};
pub(crate) use status::{display_text, is_display_text};
pub use subscribers::{ControlFrame, DataFrame, Frame, RefreshRetry, Subscription};
pub(crate) use title::{title_spins, title_words};
pub use types::{
    CellPixels, Checkpoint, TERMINAL_CHECKPOINT_SCHEMA_VERSION, TERMINAL_IMAGE_STORAGE_MAX_BYTES,
    TERMINAL_INPUT_MAX_BYTES, TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES,
    TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES, TERMINAL_SNAPSHOT_MAX_BYTES,
    TERMINAL_SNAPSHOT_TEXT_MAX_BYTES, TerminalFace, TerminalLook, TerminalMetadata,
    TerminalPixelGeometry, TerminalSize,
};

#[cfg(test)]
pub(crate) use types::snapshot_limits;
#[cfg(feature = "host")]
pub(crate) use types::{AgentRuns, ChatAgent};
pub(crate) use types::{is_valid_folder, no_helpers};

/// A part of a picture of a chat, as the chat's pipe gives it to this device: its bytes in base64
/// from `offset` of its `total`, which is 0 when the chat no longer keeps it.
pub(crate) struct PicturePart {
    pub(crate) name: String,
    pub(crate) small: bool,
    pub(crate) offset: u64,
    pub(crate) total: u64,
    pub(crate) data: String,
}

pub(crate) enum SessionChange {
    RemoteEnded {
        id: Uuid,
        instance_id: Uuid,
    },
    #[cfg(feature = "host")]
    Presence {
        id: Uuid,
        users: Vec<String>,
    },
    #[cfg(feature = "host")]
    Cwd {
        id: Uuid,
        path: std::path::PathBuf,
        repository: bool,
    },
    #[cfg(feature = "host")]
    Program {
        id: Uuid,
        program: Option<String>,
    },
    #[cfg(feature = "host")]
    Account {
        id: Uuid,
        account: Option<u8>,
    },
    #[cfg(feature = "host")]
    Settings {
        id: Uuid,
        settings: crate::agents::AgentSettings,
    },
    #[cfg(feature = "host")]
    AgentChange {
        id: Uuid,
        change: crate::agents::AgentSettings,
    },
    #[cfg(feature = "host")]
    Title {
        id: Uuid,
        title: Option<String>,
    },
    #[cfg(feature = "host")]
    Bell {
        id: Uuid,
    },
    /// A device of the terminal's owner shows the terminal.
    #[cfg(feature = "host")]
    Seen {
        id: Uuid,
    },
    #[cfg(feature = "host")]
    Status {
        id: Uuid,
        status: Option<ProgramStatus>,
    },
    #[cfg(feature = "host")]
    Context {
        id: Uuid,
        context: Option<TerminalContext>,
    },
    #[cfg(feature = "host")]
    Notification {
        id: Uuid,
        title: String,
        body: String,
    },
    #[cfg(feature = "host")]
    Prompt {
        id: Uuid,
        prompt: bool,
    },
    #[cfg(feature = "host")]
    LineEnded {
        id: Uuid,
    },
    #[cfg(feature = "host")]
    Canvas {
        id: Uuid,
    },
    #[cfg(feature = "host")]
    Chat {
        id: Uuid,
        face: Option<TerminalFace>,
        helpers: u8,
        runs: Option<AgentRuns>,
    },
    #[cfg(feature = "host")]
    Stopped {
        id: Uuid,
        stopped: bool,
    },
    /// A view on another computer asks to see what the terminal's branch folder changed.
    #[cfg(feature = "host")]
    ShowChanges {
        id: Uuid,
    },
    #[cfg(feature = "host")]
    Ended {
        id: Uuid,
        reason: crate::text::Text,
    },
    Metadata {
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
        metadata: TerminalMetadata,
    },
    RemoteInterrupted {
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
        reason: crate::text::Text,
    },
    RemotePaused {
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
    },
    RemoteResumed,
    PipeEnded {
        pipe: Uuid,
        attempt: Uuid,
        carried: bool,
    },
    /// The chat of `pipe` took the message `id`, or did not for `refusal`.
    ChatSent {
        pipe: Uuid,
        id: String,
        refusal: Option<crate::text::Text>,
    },
    /// A part of a picture that the chat of `pipe` gave this device through `attempt`.
    ChatPicture {
        pipe: Uuid,
        attempt: Option<Uuid>,
        part: PicturePart,
    },
    RemoteRoute {
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
    },
    RemoteWanted {
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
    },
    RemoteClosed {
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
        reason: crate::text::Text,
    },
    File {
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
        /// The file's name, or `None` for a pasted picture.
        name: Option<String>,
        state: crate::protocol::FileState,
        sent: u64,
        total: u64,
        message: Option<crate::text::Text>,
    },
}
