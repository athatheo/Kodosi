use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{Body, FileMeta, Ink, Paper, Stroke, StrokeId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum EditBase {
    Revision(u32),
    After { after: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Splice {
    pub at: u32,
    pub remove: u32,
    pub insert: String,
}

impl Splice {
    fn apply(self, text: &mut String) -> Option<()> {
        fn boundary(text: &str, units: u32) -> Option<usize> {
            let mut left = units as usize;
            if text.as_bytes().get(..left)?.is_ascii() {
                return Some(left);
            }
            for (byte, ch) in text.char_indices() {
                if left == 0 {
                    return Some(byte);
                }
                left = left.checked_sub(ch.len_utf16())?;
            }
            (left == 0).then_some(text.len())
        }
        let start = boundary(text, self.at)?;
        let end = start + boundary(&text[start..], self.remove)?;
        text.replace_range(start..end, &self.insert);
        Some(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct InkChange {
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub paper: Option<Paper>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remove: Option<Vec<StrokeId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub insert: Option<Vec<(usize, Stroke)>>,
}

impl InkChange {
    fn apply(self, ink: &mut Ink) -> Option<()> {
        if let Some(remove) = self.remove {
            let removed: BTreeSet<_> = remove.into_iter().collect();
            ink.strokes.retain(|stroke| !removed.contains(&stroke.id));
        }
        if let Some(insert) = self.insert {
            if let [(at, stroke)] = insert.as_slice()
                && *at == ink.strokes.len()
            {
                if ink.strokes.iter().any(|old| old.id == stroke.id) {
                    return None;
                }
                ink.strokes
                    .extend(insert.into_iter().map(|(_, stroke)| stroke));
            } else {
                let mut ids: BTreeSet<_> = ink.strokes.iter().map(|stroke| stroke.id).collect();
                let mut strokes = Vec::with_capacity(ink.strokes.len() + insert.len());
                let mut kept = std::mem::take(&mut ink.strokes).into_iter();
                for (at, stroke) in insert {
                    let gap = at.checked_sub(strokes.len())?;
                    if gap > kept.len() || !ids.insert(stroke.id) {
                        return None;
                    }
                    strokes.extend(kept.by_ref().take(gap));
                    strokes.push(stroke);
                }
                strokes.extend(kept);
                ink.strokes = strokes;
            }
        }
        ink.height = self.height;
        ink.paper = self.paper;
        Some(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Changes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<Splice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ink: Option<BTreeMap<String, Option<InkChange>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub files: Option<BTreeMap<String, Option<FileMeta>>>,
}

impl Changes {
    pub(crate) fn apply(self, mut body: Body) -> Option<Body> {
        if let Some(splice) = self.text {
            splice.apply(&mut body.text)?;
        }
        for (id, change) in self.ink.into_iter().flatten() {
            if let Some(change) = change {
                change.apply(body.ink.entry(id).or_default())?;
            } else {
                body.ink.remove(&id);
            }
        }
        for (id, file) in self.files.into_iter().flatten() {
            if let Some(file) = file {
                body.files.insert(id, file);
            } else {
                body.files.remove(&id);
            }
        }
        Some(body)
    }
}
