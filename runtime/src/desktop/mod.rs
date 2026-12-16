use serde::{Deserialize, Serialize};

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
pub(crate) use host::{Desktop, Listener, Session, Viewer, WindowLink};

pub(crate) const WINDOW_PIPE: &str = "desktop-window";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum DesktopReply {
    Failed {
        code: String,
        message: Option<String>,
    },
    Spaces {
        computer: Option<DesktopComputer>,
        computers: Vec<DesktopComputer>,
    },
    Windows {
        computer: Option<DesktopComputer>,
        windows: Vec<DesktopWindow>,
    },
    Status {
        state: String,
        result: Option<String>,
    },
    Observed {
        observation: ::desktop::Observation,
    },
    Applied {
        delivery: String,
        effect: ::desktop::Effect,
        observation: Option<::desktop::Observation>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum DesktopTool {
    Spaces {},
    Windows {
        computer: Option<String>,
        find: Option<String>,
    },
    Focus {
        window: String,
        find: Option<String>,
        computer: Option<String>,
    },
    Status {},
    WaitResume {},
    Use {
        action: ::desktop::Operation,
    },
    Release {},
}

fn short(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 512 && !text.chars().any(char::is_control)
}

impl DesktopTool {
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Focus {
                window,
                find,
                computer,
            } => {
                short(window)
                    && find.as_deref().is_none_or(short)
                    && computer.as_deref().is_none_or(short)
            }
            Self::Windows { computer, find } => {
                find.as_deref().is_none_or(short) && computer.as_deref().is_none_or(short)
            }
            Self::Use { action } => {
                action.valid() && !matches!(action, ::desktop::Operation::Stop {})
            }
            Self::Spaces {} | Self::Status {} | Self::WaitResume {} | Self::Release {} => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "do",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DesktopIntent {
    State {},
    LiveReady {},
    LiveWindow {
        pid: u32,
        window: u32,
    },
    LiveStart {
        run: String,
        generation: u64,
    },
    LiveRead {
        run: String,
        generation: u64,
        words: Option<String>,
        previous: Option<LiveControl>,
    },
    LiveChoose {
        run: String,
        generation: u64,
        basis: String,
    },
    LiveAct {
        run: String,
        generation: u64,
        reference: String,
    },
    Resume {
        run: String,
        generation: u64,
    },
    Stop {
        run: String,
    },
}

impl DesktopIntent {
    pub(crate) fn valid(&self) -> bool {
        let id = |s: &str| uuid::Uuid::parse_str(s).is_ok();
        match self {
            Self::State {} | Self::LiveReady {} => true,
            Self::LiveWindow { pid, window } => *pid > 0 && *window > 0,
            Self::LiveRead {
                run,
                generation,
                words,
                previous,
            } => {
                id(run)
                    && *generation > 0
                    && words.as_deref().is_none_or(short)
                    && previous
                        .as_ref()
                        .is_none_or(|p| words.is_some() && p.valid())
            }
            Self::LiveChoose {
                run,
                generation,
                basis: reference,
            }
            | Self::LiveAct {
                run,
                generation,
                reference,
            } => id(run) && *generation > 0 && short(reference) && reference.len() <= 96,
            Self::LiveStart { run, generation } | Self::Resume { run, generation } => {
                id(run) && *generation > 0
            }
            Self::Stop { run } => id(run),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DesktopPhase {
    #[default]
    Idle,
    Starting,
    Agent,
    Live,
    Pausing,
    Human,
    Paused,
    Stopping,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopWindow {
    #[serde(rename = "ref")]
    pub key: String,
    pub app: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct DesktopComputer {
    pub device: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct LiveControl {
    pub reference: String,
    pub label: String,
    pub kind: LiveKind,
}

impl LiveControl {
    fn valid(&self) -> bool {
        short(&self.label)
            && self.label.len() <= 160
            && short(&self.reference)
            && self.reference.len() <= 96
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LiveKind {
    Button,
    Toggle,
    Field,
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DesktopActivity {
    Inspect,
    Point,
    Click,
    Set,
    Type,
    Press,
    Scroll,
    Drag,
    Wait,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopMarker {
    // A ten-thousandth of the target window, never the viewer's scaled pixels.
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub action: DesktopActivity,
    pub step: u32,
    pub note: Option<String>,
    pub verified: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopState {
    pub phase: DesktopPhase,
    pub run: Option<String>,
    pub revision: Option<u64>,
    pub generation: u64,
    pub window: Option<String>,
    pub mine: bool,
    pub input_generation: Option<u64>,
    pub can_resume: bool,
    pub watchable: bool,
    pub watching: Vec<String>,
    pub driver: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<DesktopComputer>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub decisions: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<LiveControl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<String>,
    pub activity: Option<DesktopActivity>,
    pub marker: Option<DesktopMarker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_window: Option<u32>,
    pub result: Option<String>,
}

impl DesktopState {
    pub(crate) fn valid(&self) -> bool {
        self.local_window.is_none()
            && self.controls.len() <= 64
            && self.controls.iter().all(LiveControl::valid)
            && self.target.as_deref().is_none_or(short)
            && self
                .choice
                .as_deref()
                .is_none_or(|s| short(s) && s.len() <= 96)
            && self
                .computer
                .as_ref()
                .is_none_or(|c| short(&c.device) && short(&c.name))
            && self.input_generation.is_none_or(|n| {
                n != 0 && (n == self.generation || self.generation.checked_add(1) == Some(n))
            })
            && self.watching.len() <= crate::protocol::TERMINAL_VIEWERS_MOST + 1
            && self.watching.iter().all(|name| short(name))
            && self.driver.as_deref().is_none_or(short)
            && self
                .run
                .as_deref()
                .is_none_or(|s| uuid::Uuid::parse_str(s).is_ok())
            && self.window.as_ref().is_none_or(|s| s.len() <= 1100)
            && self.result.as_deref().is_none_or(short)
            && self.marker.as_ref().is_none_or(|m| {
                m.x.saturating_add(m.width) <= 10000
                    && m.y.saturating_add(m.height) <= 10000
                    && !matches!(m.action, DesktopActivity::Inspect | DesktopActivity::Wait)
                    && m.note.as_deref().is_none_or(short)
            })
    }
}
