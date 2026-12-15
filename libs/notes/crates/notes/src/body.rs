use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ink::{Ink, PAGE};

pub(crate) const OPEN: &str = "[ ] ";
pub(crate) const DONE: &str = "[x] ";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileMeta {
    pub name: String,
    pub mime: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Body {
    pub text: String,
    #[serde(default)]
    pub ink: BTreeMap<String, Ink>,
    #[serde(default)]
    pub files: BTreeMap<String, FileMeta>,
}

impl Body {
    pub(crate) fn only_removes_from(&self, before: &Self) -> bool {
        subsequence(before.text.chars(), self.text.chars())
            && self
                .files
                .iter()
                .all(|(id, f)| before.files.get(id) == Some(f))
            && self.ink.iter().all(|(id, ink)| {
                before.ink.get(id).is_some_and(|old| {
                    ink.height <= old.height
                        && ink.paper == old.paper
                        && (ink.sketch.is_none() || ink.sketch == old.sketch)
                        && subsequence(&old.strokes, &ink.strokes)
                })
            })
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty() && self.ink.is_empty() && self.files.is_empty()
    }

    pub(crate) fn lines(&self) -> Vec<&str> {
        lines(&self.text)
    }

    pub(crate) fn task_lines(&self) -> impl Iterator<Item = (&str, Option<Task<'_>>)> {
        let lines = self.text.split('\n').enumerate();
        let mut ahead = lines.clone();
        let mut after_block = 0;
        lines.map(move |(index, line)| {
            if index < after_block {
                return (line, None);
            }
            if line.starts_with("```")
                && let Some((end, _)) = ahead.find(|(i, text)| *i > index && text.trim() == "```")
            {
                after_block = end + 1;
            }
            (line, task(line))
        })
    }

    pub(crate) fn tidy(&mut self) {
        if !self.files.is_empty() {
            let shown: std::collections::BTreeSet<_> =
                self.text.lines().filter_map(attachment).collect();
            self.files.retain(|id, _| shown.contains(id.as_str()));
        }
        if !self.ink.is_empty() {
            let shown: std::collections::BTreeSet<_> =
                self.text.lines().filter_map(drawing).collect();
            self.ink.retain(|id, ink| {
                if id == PAGE {
                    ink.paper.is_some() || !ink.strokes.is_empty()
                } else if let Some(file) = id.strip_prefix("file:") {
                    self.files.contains_key(file) && !ink.strokes.is_empty()
                } else {
                    shown.contains(id.as_str())
                }
            });
        }
    }

    pub(crate) fn replace_text(&mut self, text: String) {
        if let Some(ink) = self.ink.get_mut(PAGE) {
            let rows = crate::diff::rows(&self.text, &text);
            for stroke in &mut ink.strokes {
                if let Some(row) = &mut stroke.row {
                    *row = rows(*row);
                }
            }
        }
        self.text = text;
    }
}

pub(crate) fn subsequence<T: PartialEq>(
    before: impl IntoIterator<Item = T>,
    after: impl IntoIterator<Item = T>,
) -> bool {
    let mut before = before.into_iter();
    after
        .into_iter()
        .all(|kept| before.any(|item| item == kept))
}

pub(crate) fn lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').collect()
    }
}

pub(crate) fn drawing(line: &str) -> Option<&str> {
    line.strip_circumfix("![](ink:", ')')
}

pub(crate) fn attachment(line: &str) -> Option<&str> {
    line.strip_circumfix("![](file:", ')')
}

pub(crate) struct Task<'a> {
    pub indent: &'a str,
    pub done: bool,
    pub words: &'a str,
}

pub(crate) fn task(line: &str) -> Option<Task<'_>> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - trimmed.len()];
    let (done, words) = match trimmed.strip_prefix(OPEN) {
        Some(words) => (false, words),
        None => (true, trimmed.strip_prefix(DONE)?),
    };
    Some(Task {
        indent,
        done,
        words,
    })
}
