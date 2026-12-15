use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{Body, FileMeta, Ink, Paper, SketchPath, Stroke, StrokeId};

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
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rows: Option<Vec<(StrokeId, u32)>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sketch: Option<Vec<SketchPath>>,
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
        if let Some(rows) = self.rows {
            let anchors: BTreeMap<_, _> = rows.into_iter().collect();
            for stroke in &mut ink.strokes {
                if let Some(row) = anchors.get(&stroke.id) {
                    stroke.row = Some(*row);
                }
            }
        }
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
        if let Some(paths) = self.sketch {
            ink.sketch = (!paths.is_empty()).then_some(paths);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_utf16_edit_preserves_the_surrounding_text_or_rejects_a_split_scalar() {
        for original in ["", "a🖊z", "漢字🟢🔵", "e\u{301}\r\n👩‍💻"] {
            let units: Vec<_> = original.encode_utf16().collect();
            for start in 0..=units.len() + 1 {
                for end in start..=units.len() + 1 {
                    let expected = units.get(..start).and_then(|prefix| {
                        let left = String::from_utf16(prefix).ok()?;
                        let right = String::from_utf16(units.get(end..)?).ok()?;
                        Some(format!("{left}λ{right}"))
                    });
                    let mut text = original.to_owned();
                    let edit = Splice {
                        at: start as u32,
                        remove: (end - start) as u32,
                        insert: "λ".into(),
                    };
                    assert_eq!(
                        edit.apply(&mut text).is_some(),
                        expected.is_some(),
                        "{original:?}, {start}..{end}"
                    );
                    assert_eq!(text, expected.as_deref().unwrap_or(original));
                }
            }
        }
    }
}
