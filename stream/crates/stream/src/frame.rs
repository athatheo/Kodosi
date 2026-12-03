use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::Codec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Delta,
    Key,
    Anchor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Encoded {
    pub codec: Codec,
    pub kind: FrameKind,
    pub mark: Option<u64>,
    pub region: Option<Region>,
    pub data: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
