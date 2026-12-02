//! Pencil drawings on a page.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One drawing. It is always 1000 units wide, so it looks the same on every screen, and `height`
/// is in the same units.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Ink {
    pub height: u32,
    pub strokes: Vec<Stroke>,
}

/// One stroke of a drawing.
///
/// `points` is a flat list of `x, y, pressure` for each point. The first point's position is
/// absolute and each later one is an offset from the point before it, which keeps the numbers
/// small. A pressure of 0 means the pencil reported none. A stroke without `tool` is a pen's, and
/// one without `color` has the color of the page's ink.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Stroke {
    pub id: u32,
    pub width: u32,
    pub points: Vec<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tool: Option<Tool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<Color>,
}

/// What drew a stroke other than a pen. A marker's stroke lies under the ink and the words, and
/// lets them show through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Marker,
}

/// The colors of the pens. Each device shows them in shades that suit its theme.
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
