use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[cfg(feature = "client")]
mod batch;
#[cfg(feature = "client")]
pub use batch::Batch;
#[cfg(feature = "client")]
mod client;
#[cfg(feature = "client")]
pub use client::Client;

pub const VERSION: u32 = 6;
pub const MAX_REQUEST: usize = 64 * 1024;
pub const MAX_REPLY: usize = 8 * 1024 * 1024;
pub const MAX_CONTROLS: usize = 256;
pub const MAX_TEXT: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub pid: u32,
    pub id: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub version: u32,
    pub window: Window,
    pub generation: String,
    pub directed: bool,
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: u32,
    pub y: u32,
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Point { note: Option<String> },
    Click { expect_ref: Option<String> },
    Set { value: String },
    Type { text: String },
    Press { key: String },
    Scroll { direction: Direction, amount: u32 },
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Inspect {
        find: Option<String>,
        #[serde(default)]
        image: bool,
    },
    Act {
        control: String,
        change: Action,
        expect: Option<String>,
    },
    ClickAt {
        view: String,
        at: Point,
    },
    Drag {
        view: String,
        from: Point,
        to: Point,
    },
    Wait {
        control: String,
        expect: String,
        seconds: u32,
    },
    Stop {},
}

impl Operation {
    pub fn valid(&self) -> bool {
        let bounded =
            |value: &str| !value.is_empty() && value.len() <= MAX_TEXT && !value.contains('\0');
        let reference = |value: &str| {
            !value.is_empty()
                && value.len() <= 96
                && value
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        };
        match self {
            Self::Inspect { find, image } => find.as_deref().is_none_or(|s| !image && bounded(s)),
            Self::Act {
                control,
                change,
                expect,
            } => {
                reference(control)
                    && expect.as_deref().is_none_or(bounded)
                    && match change {
                        Action::Point { note } => {
                            note.as_deref().is_none_or(|s| {
                                !s.trim().is_empty()
                                    && s.chars().count() <= 120
                                    && !s.chars().any(char::is_control)
                            }) && expect.is_none()
                        }
                        Action::Click { expect_ref } => expect_ref
                            .as_deref()
                            .is_none_or(|other| expect.is_some() && reference(other)),
                        Action::Set { value } => value.is_empty() || bounded(value),
                        Action::Type { text } => bounded(text),
                        Action::Press { key } => bounded(key) && key.len() <= 64,
                        Action::Scroll { amount, .. } => (1..=100).contains(amount),
                    }
            }
            Self::ClickAt { view, .. } | Self::Drag { view, .. } => reference(view),
            Self::Wait {
                control,
                expect,
                seconds,
            } => reference(control) && bounded(expect) && (1..=30).contains(seconds),
            Self::Stop {} => true,
        }
    }
}

// Only the native host can schedule a check. It is not a tool operation.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Perform(Operation),
    Check,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub generation: String,
    pub sequence: u64,
    pub command: Command,
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    pub role: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub actions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<Rect>,
}

pub fn is_toggle(role: &str) -> bool {
    let name = role.strip_prefix("AX").unwrap_or(role);
    [
        "checkbox",
        "check box",
        "switch",
        "toggle button",
        "togglebutton",
    ]
    .iter()
    .any(|kind| name.eq_ignore_ascii_case(kind))
}

fn reference_parts(reference: &str) -> Option<(&str, u64, &str)> {
    let (generation, rest) = reference.split_once('-')?;
    let (revision, key) = rest.split_once('-')?;
    let revision = revision.parse().ok()?;
    let (born, row) = key.split_once('-')?;
    (!generation.is_empty()
        && (1..=revision).contains(&born.parse::<u64>().ok()?)
        && row.parse::<usize>().ok()? < MAX_CONTROLS)
        .then_some((generation, revision, key))
}

impl Control {
    pub fn follows(&self, previous: &str) -> bool {
        matches!((reference_parts(&self.reference), reference_parts(previous)),
            (Some((current, revision, key)), Some((prior, old, original)))
                if current == prior && revision > old && key == original)
    }
}

// Each view invalidates every old ref. Only a unique native match can carry the
// original (birth revision, row) forward; a recycled row number is not a match.
pub fn control_ref(view: &str, row: usize, previous: Option<&Control>) -> String {
    if let Some((_, _, key)) = previous.and_then(|c| reference_parts(&c.reference)) {
        return format!("{view}-{key}");
    }
    let revision = view.rsplit('-').next().unwrap_or(view);
    format!("{view}-{revision}-{row}")
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub mime: String,
    pub data: String,
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub view: String,
    pub controls: Vec<Control>,
    pub partial: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<Image>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Busy,
    UserBusy,
    StaleView,
    TargetGone,
    Unsupported,
    Refused,
    OutcomeUnknown,
}

#[cfg_attr(feature = "schema", derive(specta::Type))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Unchanged,
    Sent,
    Verified,
    NotObserved,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    Ready {
        version: u32,
    },
    Checked,
    Observed {
        observation: Observation,
    },
    Applied {
        effect: Effect,
        observation: Option<Observation>,
    },
    Failed {
        code: Failure,
    },
    Stopped,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub generation: String,
    pub sequence: u64,
    pub outcome: Outcome,
}

pub fn read_frame<T: DeserializeOwned>(mut input: impl Read, limit: usize) -> io::Result<T> {
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    if size == 0 || size > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; size];
    input.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(|_| io::ErrorKind::InvalidData.into())
}

pub fn write_frame(
    mut output: impl Write,
    message: &impl Serialize,
    limit: usize,
) -> io::Result<()> {
    let data = serde_json::to_vec(message).map_err(|_| io::ErrorKind::InvalidData)?;
    let size = u32::try_from(data.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    if data.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    output.write_all(&size.to_be_bytes())?;
    output.write_all(&data)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_can_check_another_reference_but_not_an_arbitrary_selector() {
        let click = |other: &str, expected: Option<&str>| Operation::Act {
            control: "v1-1".to_owned(),
            change: Action::Click {
                expect_ref: Some(other.to_owned()),
            },
            expect: expected.map(str::to_owned),
        };
        assert!(click("v1-2", Some("1")).valid());
        assert!(!click("v1-2", None).valid());
        assert!(!click("pid:123/window:4", Some("1")).valid());
    }

    #[test]
    fn a_tool_call_cannot_substitute_a_native_target_or_delivery_mode() {
        assert!(serde_json::from_str::<Operation>(r#"{"operation":"check"}"#).is_err());
        assert!(
            serde_json::from_str::<Operation>(r#"{"operation":"inspect","directed":true}"#)
                .is_err()
        );
        for field in [
            r#""window_id":7"#,
            r#""pid":5"#,
            r#""delivery_mode":"foreground""#,
        ] {
            let message = format!(
                r#"{{"operation":"act","control":"v2-8","change":{{"action":"click",{field}}}}}"#
            );
            assert!(serde_json::from_str::<Operation>(&message).is_err());
        }
    }

    #[test]
    fn rejects_oversize_frames_before_reading_a_body_and_truncated_input() {
        let huge = u32::MAX.to_be_bytes();
        assert_eq!(
            read_frame::<Request>(&huge[..], MAX_REQUEST)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
        let mut bytes = vec![];
        write_frame(&mut bytes, &Operation::Stop {}, MAX_REQUEST).unwrap();
        bytes.pop();
        assert_eq!(
            read_frame::<Operation>(&bytes[..], MAX_REQUEST)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
