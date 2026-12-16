use serde::{Deserialize, Serialize};
use stream::{Decoder, Region, Size, viewer::Input};

use crate::link::{Access, Away, Pointer, Shape, Source, Sources};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ToScreen {
    Watch {
        size: Size,
        decoders: Vec<Decoder>,
        #[serde(default)]
        anchors: bool,
        #[serde(default)]
        opened: bool,
        #[serde(default)]
        command_key: bool,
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
    WindowInput {
        generation: u64,
        input: Input,
    },
    Show {
        source: Source,
    },
    Look {
        source: Source,
        region: Option<Region>,
        #[serde(default)]
        claim: bool,
    },
    Rate {
        bitrate: u64,
    },
    Lost {
        frame: u32,
    },
    Clipboard {
        text: String,
    },
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum Update {
    State(State),
    Motion {
        #[serde(rename = "move")]
        pointer: Option<Pointer>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sources: Option<Sources>,
    pub(crate) source: Option<Source>,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) pointer: Option<Pointer>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) shapes: Vec<Shape>,
    pub(crate) access: Access,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) away: Option<Away>,
    pub(crate) control: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) generation: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) copied: Option<String>,
}

impl State {
    pub(crate) fn after(mut self, earlier: Self) -> Self {
        if self.sources.is_none() {
            self.sources = earlier.sources;
        }
        if self.copied.is_none()
            && self.control
            && self.access.screen
            && self.away.is_none()
            && self.source == earlier.source
        {
            self.copied = earlier.copied;
        }
        self
    }
}
