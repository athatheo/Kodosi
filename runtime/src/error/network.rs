//! What can go wrong between this device and others, and the words for it.

use crate::text::Text;

#[derive(Debug)]
pub enum Error {
    Invalid {
        reason: String,
    },
    Text(Text),
    ProjectKeysPending,
    Trust(Text),
    NotAllowed(Text),
    SignedOut,
    AccountDeleted,
    AccountBanned,
    EnrollmentRequired,
    Stale,
    Busy,
    Closed,
    Io(std::io::Error),
    Http(reqwest::Error),
    Dns,
    Unreachable,
    Timeout,
    Dropped,
    Json(serde_json::Error),
    Backend {
        status: u16,
        message: Text,
        limit: Option<String>,
    },
    UpdateRequired,
    ServerOutdated,
    ChannelVersion {
        peer_newer: bool,
    },
}

impl Error {
    pub fn text(&self) -> Text {
        match self {
            Self::Invalid { reason } => Text::plain(reason.clone()),
            Self::Text(text)
            | Self::Trust(text)
            | Self::NotAllowed(text)
            | Self::Backend { message: text, .. } => text.clone(),
            Self::ProjectKeysPending => {
                text!("Access isn't ready on this device. Try again in a moment.")
            }
            Self::SignedOut => text!("Sign in to continue."),
            Self::AccountDeleted => text!("This Kodosi account was deleted."),
            Self::AccountBanned => text!(
                "This account is banned because it tried too many user names. Ask the operator of this Kodosi server to remove the ban."
            ),
            Self::EnrollmentRequired => {
                text!("This device is not approved for your account. Approve it first.")
            }
            Self::Stale => stale(),
            Self::Busy => text!("The connection is busy. Try again."),
            Self::Closed => connection_lost(),
            Self::Io(error) => Text::plain(error.to_string()),
            Self::Http(error) => Text::plain(error.to_string()),
            Self::Json(error) => Text::plain(error.to_string()),
            Self::Dns => text!(
                "Kodosi could not find the server address. Check your connection and try again."
            ),
            Self::Unreachable => {
                text!("Kodosi cannot reach the server. Check your connection and try again.")
            }
            Self::Timeout => text!(
                "The server did not respond in time, so Kodosi cannot tell if the operation worked."
            ),
            Self::Dropped => text!(
                "The connection to the server closed. Kodosi cannot tell if the operation worked."
            ),
            Self::UpdateRequired => {
                text!("This version of Kodosi is too old for the server. Update Kodosi.")
            }
            Self::ServerOutdated => {
                text!("The server uses an older version of Kodosi. Its operator must update it.")
            }
            Self::ChannelVersion { peer_newer: true } => text!(
                "The other computer has a newer version of Kodosi. Update Kodosi to open this session."
            ),
            Self::ChannelVersion { peer_newer: false } => {
                text!("The other computer has an older version of Kodosi. Update Kodosi there.")
            }
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.text().fmt(formatter)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Http(error) => Some(error),
            Self::Json(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<bytes::TryGetError> for Error {
    fn from(_: bytes::TryGetError) -> Self {
        invalid("A message ended too early.")
    }
}

impl From<Text> for Error {
    fn from(text: Text) -> Self {
        Self::Text(text)
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        if error.is_dns() {
            Self::Dns
        } else if error.is_connect() {
            Self::Unreachable
        } else if error.is_timeout() {
            Self::Timeout
        } else if error.is_request() || error.is_body() {
            Self::Dropped
        } else {
            Self::Http(error)
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn user_facing(&self) -> bool {
        !matches!(self, Self::Stale | Self::Closed)
    }

    /// The server does not take the token of the sign-in.
    pub(crate) const fn refuses_token(&self) -> bool {
        matches!(self, Self::Backend { status: 401, .. })
    }

    /// A read-only request can be repeated safely. A missing reply means the server is unreachable.
    pub(crate) fn only_asked(self) -> Self {
        match self {
            Self::Timeout | Self::Dropped => Self::Unreachable,
            error => error,
        }
    }

    pub(crate) fn unanswered(&self) -> bool {
        matches!(
            self,
            Self::Io(_)
                | Self::Http(_)
                | Self::Dns
                | Self::Unreachable
                | Self::Timeout
                | Self::Dropped
                | Self::Busy
        ) || matches!(self, Self::Backend { status, .. } if *status == 429 || *status >= 500)
    }

    pub(crate) fn dosi_quota(&self) -> bool {
        matches!(self, Self::Backend { status: 403, limit: Some(limit), .. }
            if matches!(limit.as_str(), "dosi-message" | "project-data"))
    }

    pub(crate) fn dosi_text(&self, fallback: Text) -> Text {
        match self {
            Self::SignedOut
            | Self::AccountDeleted
            | Self::AccountBanned
            | Self::EnrollmentRequired
            | Self::NotAllowed(_)
            | Self::Backend { status: 401, .. }
            | Self::UpdateRequired
            | Self::ServerOutdated => self.text(),
            Self::Trust(_) => text!("Kodosi could not verify your conversation with Dosi."),
            Self::Backend {
                status: 403,
                limit: Some(limit),
                ..
            } if limit == "project-data" => {
                text!("Dosi is out of storage space.")
            }
            Self::Backend { status, .. } if *status == 413 || self.dosi_quota() => {
                text!("This message is too large to send.")
            }
            _ => fallback,
        }
    }

    #[cfg(feature = "host")]
    pub(crate) fn retry_dosi_save(&self) -> bool {
        self.unanswered() || matches!(self, Self::ProjectKeysPending)
    }

    pub(crate) fn never_taken(&self) -> bool {
        matches!(
            self,
            Self::Backend {
                status: 400 | 413,
                ..
            }
        ) || self.dosi_quota()
    }
}

pub(crate) fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid {
        reason: reason.into(),
    }
}

pub(crate) fn stale() -> Text {
    text!("The session or the account changed. Try again.")
}

pub(crate) fn connection_lost() -> Text {
    text!("The connection was lost.")
}

/// It is true now and later on, also when the server can be reached again.
pub(crate) fn not_sent() -> Text {
    text!("The message did not go out. Send it again.")
}

pub(crate) fn file_lost() -> Text {
    text!(
        "The connection to the other computer was lost, so the file did not arrive. Send it again."
    )
}

/// Nobody knows whether the session's computer did what it was asked.
pub(crate) fn unconfirmed() -> Text {
    text!("The session's computer did not confirm the operation. Kodosi did not send it again.")
}

pub(crate) fn new_identity() -> Error {
    Error::Trust(text!(
        "This friend has a new identity. Trust it in Friends before you share or connect."
    ))
}

/// The device behind the session is none that its owner approved.
pub(crate) fn foreign_host() -> Error {
    Error::Trust(text!(
        "The session's computer is not an approved device of its owner."
    ))
}

pub(crate) fn untrusted(reason: impl Into<std::borrow::Cow<'static, str>>) -> Error {
    Error::Trust(Text::plain(reason))
}

pub(crate) fn hosted_elsewhere() -> Text {
    text!("Only the computer that hosts this session can change it.")
}

pub(crate) fn shared_with_project() -> Text {
    text!(
        "This session is shared with its project. Remove it from the project to share it with friends."
    )
}

pub(crate) fn sharing_changed() -> Text {
    text!("The sharing of this session changed. Open sharing again before you save.")
}
