//! A session's terminal, on this computer or on another one, behind one interface.

#[cfg(feature = "host")]
mod canvas_only;
mod colors;
mod context;
#[cfg(feature = "host")]
mod emulator;
mod mailbox;
mod remote;
#[cfg(feature = "host")]
mod session;
mod status;
mod subscribers;
mod title;
mod types;
mod validation;
mod views;

use std::{path::PathBuf, time::Duration};

use bytes::Bytes;
use uuid::Uuid;

use crate::files::SentFile;

pub(crate) const TYPING: Duration = Duration::from_secs(3);
pub(crate) fn someone_typing() -> crate::text::Text {
    text!("Someone is typing in this terminal. Try again in a moment.")
}
pub(crate) fn input_lost() -> crate::text::Text {
    text!("Kodosi did not send some of your last input.")
}
pub(crate) fn agent_asks() -> crate::text::Text {
    text!("The agent in this session waits for a person's answer. Try again later.")
}

pub use colors::{TerminalColors, scrollback_bytes};
pub use context::{ContextPlace, PlaceKind, TerminalContext};
pub(crate) use mailbox::{Answer, MOST_WAITING_INPUT, reserve};
pub(crate) use remote::RemoteTerminal;
pub use status::{BlockedKind, ProgramState, ProgramStatus, Waiting};
pub use subscribers::{ControlFrame, DataFrame, Frame, Subscription};
pub(crate) use title::{title_spins, title_words};
pub use types::{
    CellPixels, Checkpoint, Resize, TERMINAL_CHECKPOINT_SCHEMA_VERSION,
    TERMINAL_IMAGE_STORAGE_MAX_BYTES, TERMINAL_INPUT_MAX_BYTES,
    TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES, TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
    TERMINAL_SNAPSHOT_MAX_BYTES, TERMINAL_SNAPSHOT_TEXT_MAX_BYTES, TerminalLook, TerminalMetadata,
    TerminalSize,
};
#[cfg(feature = "host")]
pub(crate) use {
    canvas_only::CanvasOnly,
    session::{Enter, NewSession, TerminalSession},
};

#[cfg(feature = "host")]
pub(crate) use types::TERMINAL_TITLE_MAX_BYTES;
#[cfg(test)]
pub(crate) use types::snapshot_limits;
pub(crate) use types::{SessionView, ViewSize, no_helpers};

/// A session as something to reach, here or on another computer.
pub(crate) trait Terminal: Send + Sync {
    /// A new view of it, which leaves when it is dropped.
    fn subscribe(&self) -> Answer<Subscription>;
    fn focus(&self, connection: Uuid, focused: bool, returning: bool) -> Answer<()>;
    fn resize(&self, connection: Uuid, size: ViewSize, claim: bool) -> Answer<()>;
    fn read(&self, history: bool) -> Answer<String>;
    /// `confirm` asks another computer to say that the input arrived.
    fn write_input(&self, connection: Uuid, bytes: Bytes, confirm: bool) -> Answer<()>;
    fn send_input(&self, bytes: Bytes) -> Answer<()>;
    fn message(&self, text: String, delivery: Uuid) -> Answer<()>;
    fn paste(&self, text: String, pictures: Vec<SentFile>, files: Vec<PathBuf>) -> Answer<()>;
    /// Closes the session, or only interrupts what runs in it.
    fn end(&self, closing: bool) -> Answer<()>;
}

/// The canvas and the chat of a session, or Dosi's canvas, here or on another computer.
pub(crate) trait Board: Send + Sync {
    fn attach(&self, file: SentFile, page: bool) -> Answer<String>;
    fn ask(&self, request: crate::canvas::CanvasRequest) -> Answer<crate::canvas::CanvasAnswer>;
    /// Another computer knows the pipe as `pipe`. This one knows who looks as `view`, who comes
    /// back with another pipe.
    fn open(
        &self,
        pipe: Uuid,
        view: Uuid,
        key: String,
        name: String,
    ) -> Answer<crate::pipe::PipeEnds>;
}

pub(crate) enum SessionChange {
    #[cfg(feature = "host")]
    Prepared(Uuid),
    /// What a terminal here says. Dosi's canvas also says that it has news.
    #[cfg(feature = "host")]
    Here { id: Uuid, said: Said },
    /// What this view of a session on another computer says.
    There {
        id: Uuid,
        instance: Uuid,
        told: Told,
    },
    PipeEnded {
        pipe: Uuid,
        attempt: Uuid,
        carried: bool,
    },
    ChatSent {
        pipe: Uuid,
        id: String,
        refusal: Option<crate::text::Text>,
    },
    ChatPicture {
        pipe: Uuid,
        attempt: Option<Uuid>,
        part: crate::chat::PicturePart,
    },
    ChatNamed {
        pipe: Uuid,
        key: String,
        reply: tokio::sync::oneshot::Sender<crate::chat::ChatDraft>,
    },
}

pub(crate) enum Told {
    Metadata(TerminalMetadata),
    /// Nothing arrives from the other computer now, or it does again.
    Stalled(bool),
    /// The connection goes straight to the other computer, or over the server.
    Direct(bool),
    File {
        name: String,
        state: crate::files::FileState,
        sent: u64,
        total: u64,
        message: Option<crate::text::Text>,
    },
    /// Nobody looks, so it let the connection go.
    Paused,
    /// It needs the connection again.
    Wanted,
    Resumed,
    /// The last words before a new connection do not go in, or nobody knows if they did.
    WordsLost(crate::network::Carried),
    Interrupted(crate::text::Text),
    Closed(crate::text::Text),
    /// The session itself ended.
    Ended,
}

#[cfg(feature = "host")]
pub(crate) enum Said {
    /// Its record changed.
    News,
    Agent(crate::agents::AgentSettings),
    Bell,
    Seen,
    Notification {
        title: String,
        body: String,
    },
    ShowChanges,
    Ended(crate::text::Text),
}
