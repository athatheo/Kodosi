use bytes::Bytes;
use serde::{Deserialize, Serialize};
use stream::{Codec, Encoded, Format, FrameKind, Pace, Size};

use crate::message::{Dialog, MenuItem};

pub const AS_ROOT: i32 = 73;

pub const MOST_ICON: usize = 12 * 1024;

pub const VERSION: u32 = 8;

const FRAME_HEADER: usize = 8 + 1 + 1 + 8;
const KEY: u8 = 1;
const ANCHOR: u8 = 2;
const MARKED: u8 = 4;
const STILL: u8 = 8;
const SOUND: u8 = 16;
const DETAIL: u8 = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub port: u16,
    pub token: String,
}

impl Address {
    pub fn path(&self) -> String {
        format!("/{}/{VERSION}", self.token)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToEngine {
    OpenWindow {
        window: i64,
        address: String,
        size: Size,
    },
    Resize {
        window: i64,
        size: Size,
    },
    Listen {
        window: i64,
        selection: u32,
        stream: Option<u32>,
    },
    Capture {
        window: i64,
        tab: i64,
        bitrate: u32,
        format: Format,
        pace: Pace,
    },
    Format {
        window: i64,
        format: Format,
    },
    Stop {
        window: i64,
    },
    Keyframe {
        window: i64,
    },
    Recover {
        window: i64,
        marks: Vec<u64>,
    },
    Held {
        window: i64,
        marks: Vec<u64>,
    },
    Bitrate {
        window: i64,
        bitrate: u32,
    },
    Pace {
        window: i64,
        pace: Pace,
    },
    Layer {
        window: i64,
        tab: Option<i64>,
    },
    Still {
        window: i64,
    },
    Activate {
        tab: i64,
    },
    NewTab {
        window: i64,
        address: String,
        ask: Option<i64>,
    },
    CloseTab {
        tab: i64,
    },
    Dialog {
        tab: i64,
        accept: bool,
        text: Option<String>,
    },
    CloseWindow {
        window: i64,
    },
    Pick {
        tab: i64,
        frame: i64,
        menu: u32,
        choice: Option<u32>,
    },
    OpenPage {
        page: i64,
        width: u32,
        height: u32,
    },
    ResizePage {
        page: i64,
        width: u32,
        height: u32,
    },
    ClosePage {
        page: i64,
    },
    Adblock {
        enabled: bool,
        excluded: Vec<String>,
    },
    Reload {
        tab: i64,
    },
    Quit,
}

#[cfg(feature = "host")]
impl ToEngine {
    pub(crate) const fn must_arrive(&self) -> bool {
        matches!(
            self,
            Self::Stop { .. }
                | Self::CloseWindow { .. }
                | Self::ClosePage { .. }
                | Self::Adblock { .. }
                | Self::Reload { .. }
                | Self::Quit
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineTab {
    pub id: i64,
    pub window: i64,
    pub target: Option<String>,
    pub title: String,
    pub address: String,
    /// Changes even when a rapid switch away and back is coalesced.
    pub selection: Option<u32>,
    pub loading: bool,
    pub blocked: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FromEngine {
    Encodes {
        codecs: Vec<Codec>,
    },
    Tabs {
        tabs: Vec<EngineTab>,
    },
    Shape {
        tab: i64,
        shape: String,
    },
    Menu {
        tab: i64,
        frame: i64,
        menu: u32,
        items: Vec<MenuItem>,
    },
    Context {
        tab: i64,
        selection: String,
        link: Option<String>,
    },
    Copied {
        tab: i64,
        text: String,
    },
    Icon {
        tab: i64,
        png: String,
    },
    Failed {
        window: i64,
        problem: String,
    },
    Layer {
        window: i64,
        context: u32,
        revision: u32,
    },
    NoLayer {
        window: i64,
        problem: String,
    },
    PageOpened {
        page: i64,
        target: String,
    },
    TabOpened {
        ask: i64,
        target: String,
    },
    Dialog {
        tab: i64,
        dialog: Dialog,
    },
    DialogClosed {
        tab: i64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct EncodedFrame {
    pub window: i64,
    pub still: bool,
    pub picture: Encoded,
}

impl EncodedFrame {
    pub fn to_message(&self) -> Vec<u8> {
        let picture = &self.picture;
        let mut flags = match picture.kind {
            FrameKind::Delta => 0,
            FrameKind::Key => KEY,
            FrameKind::Anchor => ANCHOR,
        };
        if picture.mark.is_some() {
            flags |= MARKED;
        }
        if self.still {
            flags |= STILL;
        }
        if picture.detail.is_some() {
            flags |= DETAIL;
        }
        let mut message = Vec::with_capacity(FRAME_HEADER + picture.payload_len());
        message.extend_from_slice(&self.window.to_be_bytes());
        message.push(flags);
        message.push(picture.codec.wire());
        message.extend_from_slice(&picture.mark.unwrap_or_default().to_be_bytes());
        picture.write_payload(&mut message);
        message
    }

    pub fn from_message(message: &Bytes) -> Option<Self> {
        let header = message.get(..FRAME_HEADER)?;
        let flags = header[8];
        if flags & !(KEY | ANCHOR | MARKED | STILL | DETAIL) != 0 {
            return None;
        }
        let (detail, data) =
            Encoded::read_payload(message.slice(FRAME_HEADER..), flags & DETAIL != 0)?;
        if flags & STILL != 0 && detail.is_some() {
            return None;
        }
        let kind = if flags & KEY != 0 {
            FrameKind::Key
        } else if flags & ANCHOR != 0 {
            FrameKind::Anchor
        } else {
            FrameKind::Delta
        };
        Some(Self {
            window: i64::from_be_bytes(header[..8].try_into().ok()?),
            still: flags & STILL != 0,
            picture: Encoded {
                codec: Codec::from_wire(header[9])?,
                kind,
                mark: (flags & MARKED != 0)
                    .then(|| header[10..].try_into().ok().map(u64::from_be_bytes))
                    .flatten(),
                region: None,
                detail,
                data,
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EncodedSound {
    pub window: i64,
    pub packet: stream::sound::Packet,
}

impl EncodedSound {
    pub fn to_message(&self) -> Vec<u8> {
        let mut message = Vec::with_capacity(9 + self.packet.encoded_len());
        message.extend_from_slice(&self.window.to_be_bytes());
        message.push(SOUND);
        self.packet.write_to(&mut message);
        message
    }

    pub fn from_message(message: &Bytes) -> Option<Self> {
        if message.get(8) != Some(&SOUND) {
            return None;
        }
        Some(Self {
            window: i64::from_be_bytes(message[..8].try_into().ok()?),
            packet: stream::sound::Packet::decode(&message.slice(9..))?,
        })
    }
}
