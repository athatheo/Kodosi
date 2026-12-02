use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ink::Ink;

pub(crate) const OPEN: &str = "[ ] ";
pub(crate) const DONE: &str = "[x] ";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Body {
    pub text: String,
    #[serde(default)]
    pub ink: BTreeMap<String, Ink>,
}

impl Body {
    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    pub(crate) fn lines(&self) -> Vec<&str> {
        lines(&self.text)
    }

    pub(crate) fn tidy(&mut self) {
        let shown: Vec<&str> = self.text.lines().filter_map(drawing).collect();
        self.ink.retain(|id, _| shown.contains(&id.as_str()));
    }
}

/// Empty text has no lines, so a first line added on each of two devices merges as two lines.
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

pub(crate) fn task(line: &str) -> Option<(bool, &str)> {
    line.strip_prefix(OPEN)
        .map(|words| (false, words))
        .or_else(|| line.strip_prefix(DONE).map(|words| (true, words)))
}
