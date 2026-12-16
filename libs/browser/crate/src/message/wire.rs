use bytes::Bytes;
use serde::{Deserialize, Serialize};
use stream::{Decoder, Size, viewer};

use super::{Pointer, State};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ToWindow {
    Watch {
        size: Size,
        decoders: Vec<Decoder>,
        #[serde(default)]
        anchors: bool,
        #[serde(default)]
        opened: bool,
        #[serde(default)]
        layer: bool,
        #[serde(default)]
        chooser: Option<String>,
    },
    Listen {
        selection: u32,
        stream: Option<u32>,
    },
    Ack {
        frame: u32,
    },
    Detail {
        tile: [u32; 2],
    },
    Keyframe,
    Size {
        size: Size,
    },
    Input {
        input: Input,
    },
    Rate {
        bitrate: u64,
    },
    Lost {
        frame: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub(crate) enum Input {
    Device(viewer::Input),
    Browser(Act),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Act {
    CancelInput,
    Open {
        address: String,
    },
    Back,
    Forward,
    Reload,
    Tab {
        id: String,
    },
    NewTab,
    CloseTab {
        id: String,
    },
    Choose {
        menu: u32,
        #[serde(default)]
        choice: Option<u32>,
    },
    Dialog {
        accept: bool,
        #[serde(default)]
        text: Option<String>,
    },
    Files {
        chooser: String,
        paths: Vec<String>,
    },
    Adblock {
        enabled: bool,
        #[serde(default)]
        site: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum ToViewer {
    State(Box<State>),
    Motion { motion: Vec<Pointer> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Malformed;

impl ToWindow {
    pub(crate) fn decode(message: &[u8]) -> Result<Self, Malformed> {
        viewer::from_json(message).ok_or(Malformed)
    }
}

impl ToViewer {
    pub(crate) fn encode(&self) -> Bytes {
        viewer::json(self)
    }
}
