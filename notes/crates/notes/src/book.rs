//! How the notebook is split into units. A unit is what devices sync as one piece: the page list,
//! one page, or the days of one week.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{body::Body, date, merge};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Lines and tasks.
    Notes,
    /// Blocks of text to copy; the first line of each block is its name.
    Copy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PageEntry {
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

pub(crate) const PAGES: &str = "pages";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "unit", rename_all = "camelCase")]
pub(crate) enum Unit {
    Pages { pages: Vec<PageEntry> },
    Page { body: Body },
    Week { days: BTreeMap<String, Body> },
}

/// Limit on a unit's decompressed size, however small its compressed form is.
const MOST_UNPACKED: u64 = 4 * 1024 * 1024;
const PLAIN: u8 = 0;
const PACKED: u8 = 1;

impl Unit {
    pub(crate) fn blank(name: &str) -> Option<Self> {
        if name == PAGES {
            Some(Self::Pages { pages: Vec::new() })
        } else if let Some(id) = name.strip_prefix("page:") {
            is_id(id).then(|| Self::Page {
                body: Body::default(),
            })
        } else {
            let monday = name.strip_prefix("week:")?;
            (date::monday(monday).as_deref() == Some(monday)).then(|| Self::Week {
                days: BTreeMap::new(),
            })
        }
    }

    pub(crate) fn is_blank(&self) -> bool {
        match self {
            Self::Pages { pages } => pages.is_empty(),
            Self::Page { body } => body.is_blank() && body.ink.is_empty(),
            Self::Week { days } => days.is_empty(),
        }
    }

    /// What two copies of a unit have in common. It is the base for merging them when the state
    /// that the devices last agreed on is unknown, so that the lines keep their order and nothing
    /// either copy has counts as removed.
    pub(crate) fn shared(mine: &Self, theirs: &Self) -> Self {
        match (mine, theirs) {
            (Self::Page { body: mine }, Self::Page { body: theirs }) => Self::Page {
                body: merge::shared(mine, theirs),
            },
            (Self::Week { days: mine }, Self::Week { days: theirs }) => Self::Week {
                days: mine
                    .iter()
                    .filter_map(|(day, mine)| {
                        Some((day.clone(), merge::shared(mine, theirs.get(day)?)))
                    })
                    .collect(),
            },
            _ => Self::Pages { pages: Vec::new() },
        }
    }

    pub(crate) fn merged(base: &Self, mine: &Self, theirs: &Self) -> Self {
        match (base, mine, theirs) {
            (
                Self::Pages { pages: base },
                Self::Pages { pages: mine },
                Self::Pages { pages: theirs },
            ) => Self::Pages {
                pages: merge::pages(base, mine, theirs),
            },
            (Self::Page { body: base }, Self::Page { body: mine }, Self::Page { body: theirs }) => {
                Self::Page {
                    body: merge::body(base, mine, theirs),
                }
            }
            (Self::Week { days: base }, Self::Week { days: mine }, Self::Week { days: theirs }) => {
                let blank = Body::default();
                let mut days = BTreeMap::new();
                let all: BTreeSet<&String> = mine.keys().chain(theirs.keys()).collect();
                for day in all {
                    let of =
                        |days: &BTreeMap<String, Body>| days.get(day).unwrap_or(&blank).clone();
                    let body = merge::body(&of(base), &of(mine), &of(theirs));
                    if !body.is_blank() {
                        days.insert(day.clone(), body);
                    }
                }
                Self::Week { days }
            }
            _ => theirs.clone(),
        }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let plain = serde_json::to_vec(self).unwrap_or_default();
        let mut packer =
            flate2::write::DeflateEncoder::new(vec![PACKED], flate2::Compression::default());
        if packer.write_all(&plain).is_ok()
            && let Ok(packed) = packer.finish()
            && packed.len() <= plain.len()
        {
            return packed;
        }
        [&[PLAIN], plain.as_slice()].concat()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let (kind, rest) = bytes.split_first()?;
        match *kind {
            PLAIN => serde_json::from_slice(rest).ok(),
            PACKED => {
                let mut plain = Vec::new();
                flate2::read::DeflateDecoder::new(rest)
                    .take(MOST_UNPACKED)
                    .read_to_end(&mut plain)
                    .ok()?;
                serde_json::from_slice(&plain).ok()
            }
            _ => None,
        }
    }
}

/// A page ID becomes part of a file name, hence the restricted characters and length.
pub(crate) fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Maps a leaf to its unit, and to its day within that unit for a day leaf. A leaf is what a view
/// shows and edits as one piece: `page:<id>` or `day:<YYYY-MM-DD>`. A page is a unit of its own,
/// while a day belongs to the unit of its week.
pub(crate) fn unit_of(leaf: &str) -> Option<(String, Option<&str>)> {
    if let Some(day) = leaf.strip_prefix("day:") {
        date::is_day(day).then(|| {
            (
                format!("week:{}", date::monday(day).unwrap_or_default()),
                Some(day),
            )
        })
    } else {
        let id = leaf.strip_prefix("page:")?;
        is_id(id).then(|| (leaf.to_owned(), None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_comes_back_from_its_bytes_and_a_wrong_name_makes_none() {
        let week = Unit::Week {
            days: BTreeMap::from([(
                "2026-11-28".to_owned(),
                Body {
                    text: "Finish the total\n".repeat(40),
                    ink: BTreeMap::new(),
                },
            )]),
        };
        let bytes = week.encode();
        assert_eq!(bytes[0], PACKED);
        assert_eq!(Unit::decode(&bytes), Some(week));
        assert!(Unit::blank("week:2026-11-24").is_none());
        assert!(Unit::blank("page:../x").is_none());
        assert!(unit_of("day:2026-02-30").is_none());
        assert_eq!(
            unit_of("day:2026-11-28").map(|(unit, _)| unit).as_deref(),
            Some("week:2026-11-23")
        );
    }
}
