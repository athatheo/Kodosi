use super::{
    ChangeLine, ChangeSign, FileChange, MOST_LINES, MOST_TARGET, ToolDetail, state::start_of,
};

const MOST_PAIRS: usize = 250_000;
const CONTEXT: usize = 3;
const MOST_LINE: usize = 400;
pub(super) const MOST_FILES: usize = 64;
const MOST_MULTI_LINES: usize = 640;

#[derive(Default)]
pub(super) struct Change {
    pub(super) added: u32,
    pub(super) removed: u32,
    pub(super) lines: Vec<ChangeLine>,
}

// Compare only the changed region and three lines of context on either side.
// The common byte runs may end inside a character. Slice only at a newline.
fn around_edit<'a>(old: &'a str, new: &'a str) -> (&'a str, &'a str) {
    let head = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let start = old.as_bytes()[..head]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, b)| **b == b'\n')
        .nth(CONTEXT)
        .map_or(0, |(i, _)| i + 1);
    let (old, new) = (&old[start..], &new[start..]);
    let tail = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let trim = old.as_bytes()[old.len() - tail..]
        .iter()
        .enumerate()
        .filter(|(_, b)| **b == b'\n')
        .nth(CONTEXT)
        .map_or(0, |(i, _)| tail - i - 1);
    (&old[..old.len() - trim], &new[..new.len() - trim])
}

fn line_count(text: &str) -> usize {
    text.as_bytes().iter().filter(|&&b| b == b'\n').count()
        + usize::from(!text.is_empty() && !text.ends_with('\n'))
}

pub(super) fn between(old: &str, new: &str) -> Change {
    let mut change = Change::default();
    let (old, new) = around_edit(old, new);
    let removed = line_count(old);
    let added = line_count(new);
    if removed == 0 || added == 0 || removed.saturating_mul(added) > MOST_PAIRS {
        // Keep both sides visible even when the whole file was replaced.
        let show_removed = MOST_LINES - added.min(MOST_LINES / 2);
        for line in old.lines().take(show_removed) {
            change.push(ChangeSign::Removed, line);
        }
        for line in new.lines().take(MOST_LINES - change.lines.len()) {
            change.push(ChangeSign::Added, line);
        }
        change.removed = u32::try_from(removed).unwrap_or(u32::MAX);
        change.added = u32::try_from(added).unwrap_or(u32::MAX);
        return change;
    }
    let before = old.lines().collect::<Vec<_>>();
    let after = new.lines().collect::<Vec<_>>();
    let width = after.len() + 1;
    let mut common = vec![0_u32; (before.len() + 1) * width];
    for row in (0..before.len()).rev() {
        for column in (0..after.len()).rev() {
            common[row * width + column] = if before[row] == after[column] {
                common[(row + 1) * width + column + 1] + 1
            } else {
                common[(row + 1) * width + column].max(common[row * width + column + 1])
            };
        }
    }
    let (mut row, mut column) = (0, 0);
    while row < before.len() || column < after.len() {
        if row < before.len() && column < after.len() && before[row] == after[column] {
            change.push(ChangeSign::Same, before[row]);
            row += 1;
            column += 1;
        } else if column == after.len()
            || (row < before.len()
                && common[(row + 1) * width + column] >= common[row * width + column + 1])
        {
            change.push(ChangeSign::Removed, before[row]);
            row += 1;
        } else {
            change.push(ChangeSign::Added, after[column]);
            column += 1;
        }
    }
    change
}

pub(super) fn written(text: &str) -> Change {
    between("", text)
}

pub(super) fn hunks(diff: &str) -> Change {
    let mut change = Change::default();
    for line in diff.lines() {
        change.hunk_line(line);
    }
    change
}

impl Change {
    pub(super) fn hunk_line(&mut self, line: &str) {
        let sign = match line.as_bytes().first() {
            Some(b'+') => ChangeSign::Added,
            Some(b'-') => ChangeSign::Removed,
            Some(b' ') => ChangeSign::Same,
            _ => return,
        };
        self.push(sign, &line[1..]);
    }

    fn push(&mut self, sign: ChangeSign, line: &str) {
        match sign {
            ChangeSign::Added => self.added = self.added.saturating_add(1),
            ChangeSign::Removed => self.removed = self.removed.saturating_add(1),
            ChangeSign::Same => {}
        }
        if self.lines.len() < MOST_LINES {
            self.lines.push(ChangeLine {
                sign,
                text: line.chars().take(MOST_LINE).collect(),
            });
        }
    }

    pub(super) fn detail(self, path: String) -> ToolDetail {
        ToolDetail::Change {
            path,
            added: self.added,
            removed: self.removed,
            lines: self.lines,
            files: Vec::new(),
        }
    }

    pub(super) fn file(self, path: &str) -> FileChange {
        FileChange {
            path: start_of(path, MOST_TARGET).to_owned(),
            added: self.added,
            removed: self.removed,
            lines: self.lines,
        }
    }

    pub(super) fn then(mut self, next: Self) -> Self {
        self.added = self.added.saturating_add(next.added);
        self.removed = self.removed.saturating_add(next.removed);
        let room = MOST_LINES.saturating_sub(self.lines.len());
        self.lines.extend(next.lines.into_iter().take(room));
        self
    }
}

pub(super) fn detail_many(mut files: Vec<FileChange>) -> Option<ToolDetail> {
    let count = files.len();
    if count <= 1 {
        let first = files.pop()?;
        return Some(ToolDetail::Change {
            path: first.path,
            added: first.added,
            removed: first.removed,
            lines: first.lines,
            files: Vec::new(),
        });
    }
    let mut budget = MOST_MULTI_LINES;
    let mut added = 0_u32;
    let mut removed = 0_u32;
    let mut lines = Vec::new();
    for (index, file) in files.iter_mut().enumerate() {
        added = added.saturating_add(file.added);
        removed = removed.saturating_add(file.removed);
        // Even the last file gets a preview. Pass unused lines on to the rest.
        file.lines.truncate(budget / (count - index));
        budget -= file.lines.len();
        let room = MOST_LINES.saturating_sub(lines.len());
        lines.extend(file.lines.iter().take(room).cloned());
    }
    Some(ToolDetail::Change {
        path: files[0].path.clone(),
        added,
        removed,
        lines,
        files,
    })
}
