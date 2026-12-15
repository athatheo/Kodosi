use std::{num::NonZeroU8, sync::Arc};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub(crate) const PAGE: &str = "page:";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    Dots,
    Ruled,
    Grid,
    Thin,
    Narrow,
    Wide,
    Dotted,
    Graph,
    Cornell,
    Music,
    Calendar,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SketchPath {
    pub d: String,
    pub rgb: u32,
    pub tenths: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Ink {
    pub height: u32,
    pub strokes: Vec<Stroke>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(skip)]
    pub(crate) parts: Vec<crate::chunks::Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sketch: Option<Vec<SketchPath>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub paper: Option<Paper>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Stroke {
    pub id: StrokeId,
    pub width: u32,
    pub points: Arc<[i32]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub subunits: Option<NonZeroU8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub row: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tool: Option<Tool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<Color>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, TS)]
pub struct StrokeId(pub(crate) u64);

impl<'de> Deserialize<'de> for StrokeId {
    fn deserialize<D: serde::Deserializer<'de>>(data: D) -> Result<Self, D::Error> {
        let id = u64::deserialize(data)?;
        if id < 1 << 53 {
            Ok(Self(id))
        } else {
            Err(serde::de::Error::custom(
                "stroke ID cannot be represented exactly by the editor",
            ))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Marker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Blue,
    Red,
    Green,
    Orange,
    Purple,
    Yellow,
}
