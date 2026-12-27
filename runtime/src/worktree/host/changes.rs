use std::{fs::File, io::Read as _, time::Duration};

use kodosi_os::fs;

use super::{Worktree, WorktreeChanges};
use crate::{Error, Result, git};

const MOST_NEW_FILES: usize = 200;
const MOST_NEW_FILE_BYTES: u64 = 1024 * 1024;
const MOST_NAMES_BYTES: usize = MOST_NEW_FILES * 4096;
const MOST_DIFF_BYTES: usize = 4 * 1024 * 1024;

impl Worktree {
    pub(crate) async fn inspect(&self, preview: bool) -> Result<(Option<WorktreeChanges>, String)> {
        let mut args = vec![
            "diff",
            "--numstat",
            "-z",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
        ];
        if preview {
            args.push("--patch");
        }
        args.extend([&self.base, "--"]);
        let names = ["ls-files", "--others", "--exclude-standard", "-z"];
        let (tracked, untracked) = tokio::time::timeout(Duration::from_secs(10), async {
            let tracked = git::inspect(&self.path, &args, MOST_DIFF_BYTES).await?;
            let untracked = git::inspect(&self.path, &names, MOST_NAMES_BYTES).await?;
            Ok::<_, Error>((tracked, untracked))
        })
        .await
        .map_err(|_| Error::Busy)??;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            // With --numstat -z --patch Git separates the two sections with an empty record.
            let (counts, patch) = if preview && !tracked.is_empty() {
                let split = tracked
                    .windows(2)
                    .position(|pair| pair == [0, 0])
                    .ok_or(Error::Busy)?;
                (&tracked[..split], &tracked[split + 2..])
            } else {
                if tracked.len() > MOST_DIFF_BYTES {
                    return Err(Error::Busy);
                }
                (tracked.as_slice(), &[][..])
            };
            let mut changes = numstat(counts);
            let mut diff = String::from_utf8_lossy(patch).into_owned();
            let root = fs::open_dir(&path)?;
            for name in untracked
                .split_inclusive(|byte| *byte == 0)
                .take(MOST_NEW_FILES)
            {
                let Some(name) = name
                    .strip_suffix(&[0])
                    .and_then(|bytes| str::from_utf8(bytes).ok())
                else {
                    continue;
                };
                let Some(text) = new_text(&root, name) else {
                    continue;
                };
                let lines = u32::try_from(text.lines().count()).unwrap_or(u32::MAX);
                changes.added = changes.added.saturating_add(lines);
                if preview && diff.len() < MOST_DIFF_BYTES {
                    git::append_new_file(&mut diff, name, &text, lines);
                }
            }
            if diff.len() > MOST_DIFF_BYTES || tracked.len() > MOST_DIFF_BYTES {
                diff.truncate(diff.floor_char_boundary(MOST_DIFF_BYTES));
                diff.push_str("\n…");
            }
            let changed = changes.added > 0 || changes.removed > 0;
            Ok((changed.then_some(changes), diff))
        })
        .await
        .map_err(std::io::Error::from)?
    }
}

fn numstat(counts: &[u8]) -> WorktreeChanges {
    let mut changes = WorktreeChanges {
        added: 0,
        removed: 0,
    };
    for row in counts.split(|byte| *byte == 0) {
        let mut columns = row.split(|byte| *byte == b'\t');
        let mut count = || {
            columns
                .next()
                .and_then(|v| str::from_utf8(v).ok()?.parse().ok())
                .unwrap_or(0)
        };
        changes.added = changes.added.saturating_add(count());
        changes.removed = changes.removed.saturating_add(count());
    }
    changes
}

fn new_text(root: &File, name: &str) -> Option<String> {
    let mut parts = name.split('/');
    let leaf = parts.next_back()?;
    let mut parent = None;
    for part in parts {
        parent = Some(fs::open_dir_beneath(parent.as_ref().unwrap_or(root), part).ok()?);
    }
    let file = fs::open_file_beneath(parent.as_ref().unwrap_or(root), leaf).ok()?;
    if file.metadata().ok()?.len() > MOST_NEW_FILE_BYTES {
        return None;
    }
    let mut text = String::new();
    file.take(MOST_NEW_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= MOST_NEW_FILE_BYTES && !text.contains('\0')).then_some(text)
}
