use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::DosiMemoryLine;
use crate::{Error, Result};

const MAX_LINES: usize = 40;
const MAX_LINE_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "change",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum MemoryChange {
    Add { line: DosiMemoryLine },
    Remove { id: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Memory {
    lines: Vec<DosiMemoryLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unshared: Vec<MemoryChange>,
}

/// A line is read back to the agent in every conversation, so it carries no character that a
/// person cannot see in the app's list.
fn hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{ad}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{2069}'
                | '\u{feff}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

pub(crate) fn line(text: &str) -> Result<String> {
    let seen = text
        .chars()
        .map(|character| {
            if character.is_whitespace() {
                ' '
            } else {
                character
            }
        })
        .filter(|character| !hidden(*character))
        .collect::<String>();
    let line = seen
        .split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if line.is_empty() {
        return Err(Error::Invalid("Give the line to remember.".to_owned()));
    }
    if line.chars().count() > MAX_LINE_CHARS {
        return Err(Error::Refused(text!(
            "A line of Dosi's memory has at most {most} characters.",
            most = MAX_LINE_CHARS,
        )));
    }
    Ok(line)
}

fn same(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

pub(crate) fn apply(lines: &mut Vec<DosiMemoryLine>, change: &MemoryChange) -> bool {
    match change {
        MemoryChange::Add { line } => {
            let known = lines
                .iter()
                .any(|known| known.id == line.id || same(&known.text, &line.text));
            if known || lines.len() >= MAX_LINES {
                return false;
            }
            lines.push(line.clone());
            true
        }
        MemoryChange::Remove { id } => {
            let before = lines.len();
            lines.retain(|line| line.id != *id);
            lines.len() != before
        }
    }
}

impl Memory {
    pub(super) fn lines(&self) -> &[DosiMemoryLine] {
        &self.lines
    }

    pub(super) fn add(
        &mut self,
        text: &str,
        limit: bool,
        at: i64,
        shared: bool,
    ) -> Result<DosiMemoryLine> {
        let text = line(text)?;
        if let Some(known) = self.lines.iter().find(|known| same(&known.text, &text)) {
            return Ok(known.clone());
        }
        if self.lines.len() >= MAX_LINES {
            return Err(Error::Refused(text!(
                "Dosi's memory is full with {most} lines. Remove a line, then add this one.",
                most = MAX_LINES,
            )));
        }
        let line = DosiMemoryLine {
            id: Uuid::now_v7().to_string(),
            text,
            limit,
            at,
        };
        self.change(MemoryChange::Add { line: line.clone() }, shared);
        Ok(line)
    }

    /// `reference` is a line's id, the end of its id, or its text.
    pub(super) fn remove(
        &mut self,
        reference: &str,
        limits: bool,
        shared: bool,
    ) -> Result<DosiMemoryLine> {
        let reference = reference.trim();
        let found = self
            .lines
            .iter()
            .find(|line| line.id == reference || same(&line.text, reference))
            .or_else(|| {
                let mut ends = self
                    .lines
                    .iter()
                    .filter(|line| reference.len() >= 4 && line.id.ends_with(reference));
                ends.next().filter(|_| ends.next().is_none())
            })
            .cloned()
            .ok_or_else(|| Error::Invalid("The memory has no such line.".to_owned()))?;
        if found.limit && !limits {
            return Err(Error::Invalid(
                "This line is a limit that the user set. Only the user removes it, in Kodosi's settings.".to_owned(),
            ));
        }
        self.change(
            MemoryChange::Remove {
                id: found.id.clone(),
            },
            shared,
        );
        Ok(found)
    }

    fn change(&mut self, change: MemoryChange, shared: bool) {
        apply(&mut self.lines, &change);
        if shared {
            self.unshared.push(change);
        }
    }

    pub(super) fn unshared(&self) -> Vec<MemoryChange> {
        self.unshared.clone()
    }

    pub(super) const fn waits(&self) -> bool {
        !self.unshared.is_empty()
    }

    /// The server's lines are the memory, with the changes that it does not have yet on top.
    pub(super) fn adopt(&mut self, mut lines: Vec<DosiMemoryLine>, sent: usize) -> bool {
        lines.truncate(MAX_LINES);
        let before = std::mem::replace(&mut self.lines, lines);
        self.unshared.drain(..sent.min(self.unshared.len()));
        for change in &self.unshared {
            apply(&mut self.lines, change);
        }
        self.lines != before || sent > 0
    }

    pub(super) fn section(&self) -> String {
        let list = |limit: bool| {
            self.lines
                .iter()
                .filter(|line| line.limit == limit)
                .map(|line| format!("- {}", line.text))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let (facts, limits) = (list(false), list(true));
        let mut section = String::new();
        if !limits.is_empty() {
            section.push_str("## Limits that the user set\n\nThe user set these in their own words. They hold in every turn, and only the user lifts one.\n\n");
            section.push_str(&limits);
            section.push_str("\n\n");
        }
        if !facts.is_empty() {
            section.push_str("## What you remember about the user\n\n");
            section.push_str(&facts);
            section.push_str("\n\n");
        }
        section
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(lines: &[(&str, bool)]) -> Memory {
        let mut memory = Memory::default();
        for (text, limit) in lines {
            memory.add(text, *limit, 1, true).unwrap();
        }
        memory
    }

    #[test]
    fn a_line_keeps_only_what_a_person_can_see() {
        assert_eq!(
            line("  Answers\u{200b} in\n short\u{202e} lines.\t ").unwrap(),
            "Answers in short lines."
        );
        assert!(line(" \u{feff}\n").is_err());
        assert!(line(&"a".repeat(MAX_LINE_CHARS + 1)).is_err());
    }

    #[test]
    fn the_same_line_is_kept_once_and_a_full_memory_refuses_a_new_line() {
        let mut memory = memory(&[("Their Linux box is tower.", false)]);
        let again = memory
            .add("their linux box is TOWER.", false, 2, true)
            .unwrap();
        assert_eq!(memory.lines().len(), 1);
        assert_eq!(again.id, memory.lines()[0].id);
        for number in 1..MAX_LINES {
            memory
                .add(&format!("Fact {number}"), false, 2, true)
                .unwrap();
        }
        assert!(matches!(
            memory.add("One more", false, 3, true),
            Err(Error::Refused(_))
        ));
    }

    #[test]
    fn only_the_person_removes_a_limit() {
        let mut memory = memory(&[
            ("Never close my sessions without asking.", true),
            ("Likes short answers.", false),
        ]);
        let limit = memory.lines()[0].id.clone();
        assert!(matches!(
            memory.remove(&limit, false, true),
            Err(Error::Invalid(_))
        ));
        memory.remove("likes short answers.", false, true).unwrap();
        memory
            .remove(&limit[limit.len() - 6..], true, true)
            .unwrap();
        assert_eq!(memory.lines(), []);
    }

    #[test]
    fn the_lines_of_the_server_keep_the_changes_that_it_does_not_have_yet() {
        let mut memory = memory(&[("Kept here first.", false)]);
        let sent = memory.unshared().len();
        memory
            .add("Added while the first change travelled.", false, 2, true)
            .unwrap();
        let server = vec![
            DosiMemoryLine {
                id: "other".to_owned(),
                text: "From the other computer.".to_owned(),
                limit: false,
                at: 1,
            },
            memory.lines()[0].clone(),
        ];
        assert!(memory.adopt(server, sent));
        let texts: Vec<_> = memory
            .lines()
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(
            texts,
            [
                "From the other computer.",
                "Kept here first.",
                "Added while the first change travelled."
            ]
        );
        assert_eq!(memory.unshared().len(), 1);
    }

    #[test]
    fn the_agent_reads_limits_before_facts() {
        let memory = memory(&[
            ("Likes short answers.", false),
            ("Send nothing before I saw it.", true),
        ]);
        let section = memory.section();
        let limit = section.find("- Send nothing before I saw it.").unwrap();
        let fact = section.find("- Likes short answers.").unwrap();
        assert!(limit < fact);
        assert_eq!(Memory::default().section(), "");
    }
}
