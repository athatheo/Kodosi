use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ink::Ink;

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

    pub(crate) fn tidy(&mut self) {
        if !self.ink.is_empty() {
            let shown: std::collections::BTreeSet<_> =
                self.text.lines().filter_map(drawing).collect();
            self.ink.retain(|id, _| shown.contains(id.as_str()));
        }
        if !self.files.is_empty() {
            let shown: std::collections::BTreeSet<_> =
                self.text.lines().filter_map(attachment).collect();
            self.files.retain(|id, _| shown.contains(id.as_str()));
        }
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

pub(crate) fn task(line: &str) -> Option<(bool, &str)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    trimmed
        .strip_prefix(OPEN)
        .map(|words| (false, words))
        .or_else(|| trimmed.strip_prefix(DONE).map(|words| (true, words)))
}

pub(crate) fn task_with_indent(line: &str) -> Option<(&str, bool, &str)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - trimmed.len()];
    trimmed
        .strip_prefix(OPEN)
        .map(|words| (indent, false, words))
        .or_else(|| {
            trimmed
                .strip_prefix(DONE)
                .map(|words| (indent, true, words))
        })
}
