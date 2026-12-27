use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{block::Block, body::Body, date, merge};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Notes,
    Copy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PageEntry {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub category: String,
}

/// The notes and their categories, in the person's order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct List {
    pub pages: Vec<PageEntry>,
    #[serde(default)]
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct File {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub data: String,
}

pub(crate) const PAGES: &str = "pages";

/// What syncs as one piece.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "unit", rename_all = "camelCase")]
pub(crate) enum Unit {
    Pages(List),
    Page { body: Body },
    Week { days: BTreeMap<String, Body> },
    Ink { block: Block },
    File(File),
}

pub(crate) const MOST_UNPACKED: usize = 4 * 1024 * 1024;
const PLAIN: u8 = 0;
const PACKED: u8 = 1;

impl Unit {
    pub(crate) fn blank(name: &str) -> Option<Self> {
        if name == PAGES {
            return Some(Self::Pages(List::default()));
        }
        let (kind, id) = name.split_once(':')?;
        match kind {
            "page" => is_id(id).then(|| Self::Page {
                body: Body::default(),
            }),
            "week" => (date::monday(id).as_deref() == Some(id)).then(|| Self::Week {
                days: BTreeMap::new(),
            }),
            "ink" => {
                (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Self::Ink {
                    block: Block::default(),
                })
            }
            "file" => is_id(id).then(|| Self::File(File::default())),
            _ => None,
        }
    }

    pub(crate) fn is_blank(&self) -> bool {
        match self {
            Self::Pages(list) => list.pages.is_empty() && list.categories.is_empty(),
            Self::Page { body } => body.is_blank(),
            Self::Week { days } => days.is_empty(),
            Self::Ink { block } => block.is_empty(),
            Self::File(file) => file.data.is_empty(),
        }
    }

    pub(crate) fn bodies(&self) -> impl Iterator<Item = &Body> {
        let (page, week) = match self {
            Self::Page { body } => (Some(body), None),
            Self::Week { days } => (None, Some(days)),
            _ => (None, None),
        };
        page.into_iter()
            .chain(week.into_iter().flat_map(BTreeMap::values))
    }

    pub(crate) fn bodies_mut(&mut self) -> impl Iterator<Item = &mut Body> {
        let (page, week) = match self {
            Self::Page { body } => (Some(body), None),
            Self::Week { days } => (None, Some(days)),
            _ => (None, None),
        };
        page.into_iter()
            .chain(week.into_iter().flat_map(BTreeMap::values_mut))
    }

    /// Common base for merging two notebooks for the first time.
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
            (Self::File(_), Self::File(_)) => Self::File(File::default()),
            _ => Self::Pages(List::default()),
        }
    }

    pub(crate) fn merged(base: &Self, mine: &Self, theirs: &Self) -> Self {
        match (base, mine, theirs) {
            (Self::Pages(base), Self::Pages(mine), Self::Pages(theirs)) => {
                Self::Pages(merge::list(base, mine, theirs))
            }
            (Self::Page { body: base }, Self::Page { body: mine }, Self::Page { body: theirs }) => {
                Self::Page {
                    body: merge::body(base, mine, theirs),
                }
            }
            (Self::Week { days: base }, Self::Week { days: mine }, Self::Week { days: theirs }) => {
                let blank = Body::default();
                let all: BTreeSet<&String> = mine.keys().chain(theirs.keys()).collect();
                let days = all
                    .into_iter()
                    .map(|day| {
                        let of = |days: &'_ BTreeMap<String, Body>| {
                            days.get(day).unwrap_or(&blank).clone()
                        };
                        (day.clone(), merge::body(&of(base), &of(mine), &of(theirs)))
                    })
                    .filter(|(_, body)| !body.is_blank())
                    .collect();
                Self::Week { days }
            }
            (Self::File(_), Self::File(file), Self::File(_)) if !file.data.is_empty() => {
                mine.clone()
            }
            _ => theirs.clone(),
        }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        Self::pack(serde_json::to_vec(self).unwrap_or_default())
    }

    pub(crate) fn fits_edit(
        &self,
        previous: Option<&Self>,
        limit: usize,
        only_removes: impl FnOnce() -> bool,
    ) -> bool {
        let Ok(plain) = serde_json::to_vec(self) else {
            return false;
        };
        let length = plain.len();
        if length < limit {
            return true;
        }
        let too_long = length > MOST_UNPACKED;
        let size = Self::pack(plain).len();
        if size <= limit && !too_long {
            return true;
        }
        let Some(old) = previous.and_then(|unit| serde_json::to_vec(unit).ok()) else {
            return false;
        };
        if too_long && length > old.len() {
            return false;
        }
        let old_size = Self::pack(old).len();
        size <= old_size || ((too_long || old_size > limit) && only_removes())
    }

    pub(crate) fn for_sync(&self) -> io::Result<Option<Vec<u8>>> {
        let plain = serde_json::to_vec(self)?;
        Ok((plain.len() <= MOST_UNPACKED).then(|| Self::pack(plain)))
    }

    fn pack(plain: Vec<u8>) -> Vec<u8> {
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
            PLAIN if rest.len() <= MOST_UNPACKED => serde_json::from_slice(rest).ok(),
            PACKED => {
                let mut plain = Vec::new();
                flate2::read::DeflateDecoder::new(rest)
                    .take(MOST_UNPACKED as u64 + 1)
                    .read_to_end(&mut plain)
                    .ok()?;
                if plain.len() > MOST_UNPACKED {
                    return None;
                }
                serde_json::from_slice(&plain).ok()
            }
            _ => None,
        }
    }
}

pub(crate) fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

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
    fn a_small_compressed_merge_is_not_sent_if_another_device_cannot_unpack_it() {
        let unit = Unit::Page {
            body: Body {
                text: "x".repeat(MOST_UNPACKED),
                ..Body::default()
            },
        };
        assert!(unit.for_sync().unwrap().is_none());
        assert!(Unit::decode(&unit.encode()).is_none());
    }

    #[test]
    fn a_unit_comes_back_from_its_bytes_and_a_wrong_name_makes_none() {
        let week = Unit::Week {
            days: BTreeMap::from([(
                "2026-11-28".to_owned(),
                Body {
                    text: "Finish the total\n".repeat(40),
                    ink: BTreeMap::new(),
                    files: BTreeMap::new(),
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
