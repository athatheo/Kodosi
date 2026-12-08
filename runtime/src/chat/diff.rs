use super::{
    ChangeLine, ChangeSign, FileChange, MOST_LINES, MOST_TARGET, ToolDetail, state::start_of,
};

const MOST_PAIRS: usize = 250_000;
const MOST_LINE: usize = 400;
const MOST_FILES: usize = 64;
const MOST_MULTI_LINES: usize = 640;

pub(super) struct Change {
    pub(super) added: u32,
    pub(super) removed: u32,
    pub(super) lines: Vec<ChangeLine>,
}

pub(super) fn between(old: &str, new: &str) -> Change {
    let before = old.lines().collect::<Vec<_>>();
    let after = new.lines().collect::<Vec<_>>();
    let mut change = Change {
        added: 0,
        removed: 0,
        lines: Vec::new(),
    };
    if before.len().saturating_mul(after.len()) > MOST_PAIRS {
        for line in before {
            change.push(ChangeSign::Removed, line);
        }
        for line in after {
            change.push(ChangeSign::Added, line);
        }
        return change;
    }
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
    let mut change = Change {
        added: 0,
        removed: 0,
        lines: Vec::new(),
    };
    for line in diff.lines() {
        let sign = match line.as_bytes().first() {
            Some(b'+') => ChangeSign::Added,
            Some(b'-') => ChangeSign::Removed,
            Some(b' ') => ChangeSign::Same,
            _ => continue,
        };
        change.push(sign, &line[1..]);
    }
    change
}

impl Change {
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

    pub(super) fn file(self, path: String) -> FileChange {
        FileChange {
            path: start_of(&path, MOST_TARGET).to_owned(),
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

pub(super) fn detail_many(files: Vec<FileChange>) -> Option<ToolDetail> {
    let mut iter = files.into_iter().take(MOST_FILES);
    let first = iter.next()?;
    let rest: Vec<FileChange> = iter.collect();
    if rest.is_empty() {
        return Some(ToolDetail::Change {
            path: first.path,
            added: first.added,
            removed: first.removed,
            lines: first.lines,
            files: Vec::new(),
        });
    }
    let mut all = Vec::with_capacity(1 + rest.len());
    all.push(first);
    all.extend(rest);
    let per_file_cap = (MOST_MULTI_LINES / all.len()).clamp(16, MOST_LINES);
    let mut budget = MOST_MULTI_LINES;
    let mut added = 0_u32;
    let mut removed = 0_u32;
    let mut lines = Vec::new();
    for file in &mut all {
        added = added.saturating_add(file.added);
        removed = removed.saturating_add(file.removed);
        let keep = file.lines.len().min(per_file_cap).min(budget);
        file.lines.truncate(keep);
        budget = budget.saturating_sub(keep);
        let room = MOST_LINES.saturating_sub(lines.len());
        lines.extend(file.lines.iter().take(room).cloned());
    }
    Some(ToolDetail::Change {
        path: all[0].path.clone(),
        added,
        removed,
        lines,
        files: all,
    })
}
