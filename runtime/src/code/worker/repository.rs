use std::{hash::Hasher as _, time::Duration};

use serde::Serialize;
use serde_json::{Value, json};

use super::{
    Answer, Folder, Reply,
    files::{FILE_BYTES, check_path},
};
use crate::{git, hex::sha256_hex};

const GIT_BYTES: usize = 2 * 1024 * 1024;
const MOST_FILES: usize = 4096;
const PAGE: usize = 50;
const PATCH: &[&str] = &[
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--no-renames",
    "--patch",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

#[derive(Default, Serialize)]
struct Status {
    branch: String,
    head: String,
    index: String,
    files: Vec<Change>,
    truncated: bool,
}

#[derive(Serialize)]
struct Change {
    path: String,
    staged: String,
    unstaged: String,
}

fn letter(byte: u8) -> String {
    if byte == b'.' {
        String::new()
    } else {
        char::from(byte).to_string()
    }
}

impl Status {
    fn add(&mut self, path: &str, staged: u8, unstaged: u8) {
        if self.files.len() >= MOST_FILES || check_path(path).is_err() {
            self.truncated = true;
        } else {
            self.files.push(Change {
                path: path.to_owned(),
                staged: letter(staged),
                unstaged: letter(unstaged),
            });
        }
    }

    /// The token covers HEAD, its branch, and the paths, modes and full object
    /// IDs staged for this commit. Refreshes of index timestamps don't invalidate it.
    fn parse(checkout: u64, output: &[u8]) -> Reply<Self> {
        let mut status = Self::default();
        let mut staged = checkout.to_le_bytes().to_vec();
        for row in output.split_inclusive(|&b| b == 0) {
            let Some(row) = row.strip_suffix(&[0]).and_then(|b| str::from_utf8(b).ok()) else {
                status.truncated = true;
                continue;
            };
            if let Some(oid) = row.strip_prefix("# branch.oid ") {
                if oid != "(initial)" {
                    status.head = oid.to_owned();
                }
            } else if let Some(name) = row.strip_prefix("# branch.head ") {
                status.branch = name.to_owned();
            } else if let Some(name) = row.strip_prefix("? ") {
                status.add(name, b'.', b'?');
            } else if row.starts_with("1 ") {
                // 1 XY sub mH mI mW hH hI path. Renames are a deletion and
                // addition so that each operation names exactly one path.
                let fields: Vec<_> = row.splitn(9, ' ').collect();
                let [_, xy, _, _, mode, _, _, oid, name] = fields.as_slice() else {
                    return Err("git");
                };
                let [x, y] = xy.as_bytes() else {
                    return Err("git");
                };
                if *x != b'.' {
                    staged.extend_from_slice(format!("{mode} {oid} {name}\0").as_bytes());
                }
                status.add(name, *x, *y);
            } else if row.starts_with("u ") {
                let name = row.splitn(11, ' ').nth(10).ok_or("git")?;
                // Conflicts are complete entries. A person may stage a resolution
                // without first resolving every other path.
                staged.extend_from_slice(row.as_bytes());
                staged.push(0);
                status.add(name, b'.', b'U');
            } else if !row.starts_with("# ") {
                status.truncated = true;
            }
        }
        if status.branch.is_empty() {
            return Err("git");
        }
        status.truncated |= output.len() > GIT_BYTES;
        // A visible path can still be staged in a very large checkout. Committing
        // requires a complete list, checked again by the worker.
        staged.push(u8::from(status.truncated));
        staged.extend_from_slice(format!("{} {}", status.branch, status.head).as_bytes());
        status.index = sha256_hex(&staged);
        Ok(status)
    }
}

#[derive(Serialize)]
struct Commit<'a> {
    oid: &'a str,
    subject: &'a str,
    author: &'a str,
    time: i64,
}

fn commits(output: &[u8]) -> Reply<Vec<Commit<'_>>> {
    if output.len() > GIT_BYTES {
        return Err("tooLarge");
    }
    let text = str::from_utf8(output).map_err(|_| "git")?;
    let mut fields = text.split_terminator('\0');
    let mut result = Vec::new();
    while let Some(oid) = fields.next() {
        let author = fields.next().ok_or("git")?;
        let time = fields.next().and_then(|n| n.parse().ok()).ok_or("git")?;
        let subject = fields.next().ok_or("git")?;
        result.push(Commit {
            oid,
            author,
            time,
            subject,
        });
    }
    Ok(result)
}

fn changed_paths(output: &[u8]) -> (Vec<(&str, &str)>, bool) {
    let mut records = output.split_inclusive(|&b| b == 0);
    let mut paths = Vec::new();
    let mut truncated = output.len() > GIT_BYTES;
    fn decode(row: &[u8]) -> Option<&str> {
        row.strip_suffix(&[0])
            .and_then(|bytes| str::from_utf8(bytes).ok())
    }
    while let Some(record) = records.next() {
        let Some((status, path)) = decode(record).zip(records.next().and_then(decode)) else {
            truncated = true;
            continue;
        };
        if paths.len() == MOST_FILES || check_path(path).is_err() {
            truncated = true;
        } else {
            paths.push((status, path));
        }
    }
    (paths, truncated)
}

impl Folder {
    pub(super) fn is_git(&self) -> bool {
        std::fs::symlink_metadata(self.root.join(".git")).is_ok_and(|m| m.is_dir() || m.is_file())
    }

    pub(super) async fn git(&self, arguments: &[&str], most: usize) -> Reply<Vec<u8>> {
        if !self.is_git() {
            return Err("git");
        }
        // Do not run a configured filesystem monitor while inspecting the tree.
        let args = [
            &[
                "--literal-pathspecs",
                "--no-pager",
                "-c",
                "core.fsmonitor=false",
            ][..],
            arguments,
        ]
        .concat();
        tokio::time::timeout(Duration::from_secs(12), git::read(&self.root, &args, most))
            .await
            .map_err(|_| "busy")?
            .map_err(|_| "git")
    }

    async fn oid(&self, value: &str) -> Reply<String> {
        if !(4..=64).contains(&value.len()) || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid");
        }
        let name = format!("{value}^{{commit}}");
        let bytes = self
            .git(&["rev-parse", "--verify", "--end-of-options", &name], 65)
            .await?;
        let oid = str::from_utf8(&bytes).map_err(|_| "git")?.trim_end();
        if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("git");
        }
        Ok(oid.to_owned())
    }

    pub(super) async fn blob(&self, commit: &str, path: &str) -> Reply<Vec<u8>> {
        check_path(path)?;
        let oid = self.oid(commit).await?;
        let bytes = self
            .git(&["cat-file", "blob", &format!("{oid}:{path}")], FILE_BYTES)
            .await?;
        if bytes.len() > FILE_BYTES {
            return Err("tooLarge");
        }
        Ok(bytes)
    }

    async fn changes(&self) -> Reply<Status> {
        let bytes = self
            .git(
                &[
                    "status",
                    "--porcelain=v2",
                    "--branch",
                    "-z",
                    "--no-renames",
                    "--untracked-files=all",
                    "--ignore-submodules=none",
                ],
                GIT_BYTES,
            )
            .await?;
        Status::parse(self.checkout().finish(), &bytes)
    }

    pub(super) async fn status(&self, base: Option<&str>) -> Reply {
        let git = self.is_git();
        let mut status = if git {
            self.changes().await?
        } else {
            Status::default()
        };
        if let Some(base) = base {
            let oid = self.oid(base).await?;
            let changes = self
                .git(
                    &[
                        "diff",
                        "--name-status",
                        "-z",
                        "--no-renames",
                        "--no-ext-diff",
                        "--no-textconv",
                        &oid,
                        "--",
                    ],
                    GIT_BYTES,
                )
                .await?;
            let (paths, truncated) = changed_paths(&changes);
            status.truncated |= truncated;
            status.files.retain(|file| file.unstaged == "?");
            for (letter, path) in paths {
                status.add(path, b'.', *letter.as_bytes().first().ok_or("git")?);
            }
            status.index.clear(); // The branch comparison is read-only.
        }
        let mut result = serde_json::to_value(status).map_err(|_| "failed")?;
        result["name"] = json!(self.root.file_name().unwrap_or_default().to_string_lossy());
        result["root"] = json!(self.root);
        result["git"] = json!(git);
        Ok(result)
    }

    async fn log(
        &self,
        limit: usize,
        skip: usize,
        head: &str,
        path: Option<&str>,
    ) -> Reply<Vec<u8>> {
        let take = format!("--max-count={limit}");
        let offset = format!("--skip={skip}");
        let mut args = vec![
            "log",
            "-z",
            "--format=%H%x00%an%x00%at%x00%s",
            "--no-show-signature",
            &take,
            &offset,
            head,
            "--",
        ];
        if let Some(path) = path {
            check_path(path)?;
            args.push(path);
        }
        self.git(&args, GIT_BYTES).await
    }

    pub(super) async fn history(
        &self,
        skip: usize,
        head: Option<&str>,
        path: Option<&str>,
    ) -> Reply {
        if skip > 100_000 {
            return Err("invalid");
        }
        let head = match head {
            Some(head) => self.oid(head).await?,
            None => self.changes().await?.head,
        };
        if head.is_empty() {
            return Ok(json!({"commits": [], "more":false}));
        }
        let output = self.log(PAGE + 1, skip, &head, path).await?;
        let mut entries = commits(&output)?;
        let more = entries.len() > PAGE;
        entries.truncate(PAGE);
        Ok(json!({"commits":entries,"more":more}))
    }

    pub(super) async fn commit(&self, commit: &str) -> Reply {
        let oid = self.oid(commit).await?;
        let log = self.log(1, 0, &oid, None).await?;
        let first = commits(&log)?.pop().ok_or("git")?;
        let mut result = serde_json::to_value(first).map_err(|_| "git")?;
        let output = self
            .git(
                &[
                    "diff-tree",
                    "-r",
                    "--root",
                    "--diff-merges=first-parent",
                    "--no-commit-id",
                    "--name-status",
                    "--no-renames",
                    "-z",
                    &oid,
                    "--",
                ],
                GIT_BYTES,
            )
            .await?;
        let (paths, truncated) = changed_paths(&output);
        result["files"] = Value::Array(
            paths
                .into_iter()
                .map(|(status, path)| json!({"status":status,"path":path}))
                .collect(),
        );
        result["truncated"] = json!(truncated);
        Ok(result)
    }

    pub(super) async fn file_token(&self, path: &str, staged: bool) -> Reply<String> {
        check_path(path)?;
        if staged {
            let output = self
                .git(&["ls-files", "--stage", "-z", "--", path], 16 * 1024)
                .await?;
            if output.is_empty() {
                return Ok("deleted".to_owned());
            }
            if output.len() > 16 * 1024
                || output.split_inclusive(|&byte| byte == 0).any(|row| {
                    row.strip_suffix(&[0])
                        .and_then(|line| line.splitn(2, |&b| b == b'\t').nth(1))
                        != Some(path.as_bytes())
                })
            {
                return Err("invalid");
            }
            return Ok(sha256_hex(&output));
        }
        match self.snapshot(path) {
            Ok(snapshot) => Ok(snapshot.version),
            Err("missing") => Ok("deleted".to_owned()),
            Err(code) => Err(code),
        }
    }

    pub(super) async fn diff(
        &self,
        path: &str,
        staged: bool,
        commit: Option<&str>,
        base: Option<&str>,
    ) -> Reply {
        check_path(path)?;
        if staged && (commit.is_some() || base.is_some()) || commit.is_some() && base.is_some() {
            return Err("invalid");
        }
        let working = !staged && commit.is_none();
        let version = if commit.is_none() {
            self.file_token(path, staged).await?
        } else {
            String::new()
        };
        let mut args = vec!["diff"];
        let oid;
        if let Some(commit) = commit {
            oid = self.oid(commit).await?;
            args = vec![
                "show",
                "--format=",
                "--diff-merges=first-parent",
                "--root",
                "--no-show-signature",
                &oid,
            ];
        } else if let Some(base) = base {
            oid = self.oid(base).await?;
            args.push(&oid);
        } else if staged {
            args.push("--cached");
        }
        args.extend_from_slice(PATCH);
        args.extend(["--", path]);
        let mut patch = self.git(&args, GIT_BYTES).await?;
        if working && patch.is_empty() && version != "deleted" {
            let names = self
                .git(
                    &[
                        "ls-files",
                        "-z",
                        "--others",
                        "--exclude-standard",
                        "--",
                        path,
                    ],
                    4097,
                )
                .await?;
            if names.strip_suffix(&[0]) == Some(path.as_bytes()) {
                patch = new_file(path, &self.snapshot(path)?.bytes)?;
            }
        }
        if commit.is_none() && version != self.file_token(path, staged).await? {
            return Err("changed");
        }
        let truncated = patch.len() > GIT_BYTES;
        patch.truncate(GIT_BYTES);
        Ok(
            json!({"patch":String::from_utf8_lossy(&patch),"truncated":truncated,"version": version}),
        )
    }

    async fn reviewed(&self, index: &str) -> Reply<Status> {
        if index.is_empty() {
            return Err("invalid");
        }
        let status = self.changes().await?;
        if status.index != index {
            return Err("changed");
        }
        Ok(status)
    }

    pub(super) async fn stage(&self, path: &str, index: &str, version: Option<&str>) -> Answer {
        check_path(path)?;
        let status = self.reviewed(index).await?;
        let file = status
            .files
            .iter()
            .find(|f| f.path == path)
            .ok_or("changed")?;
        // Scope literal matching to this path only. A global --literal-pathspecs
        // flag would leak to Git commands launched by the repository's hooks.
        let literal = format!(":(literal){path}");
        if let Some(expected) = version {
            if file.unstaged.is_empty() || self.file_token(path, false).await? != expected {
                return Err("changed".into());
            }
            self.write_git(&["add", "--", &literal]).await
        } else {
            if file.staged.is_empty() {
                return Err("changed".into());
            }
            if status.head.is_empty() {
                self.write_git(&["rm", "--cached", "--quiet", "--", &literal])
                    .await
            } else {
                self.write_git(&[
                    "restore",
                    "--staged",
                    "--source",
                    &status.head,
                    "--",
                    &literal,
                ])
                .await
            }
        }
    }

    pub(super) async fn commit_staged(&self, index: &str, message: &str) -> Answer {
        if message.trim().is_empty() || message.contains('\0') || message.len() > 8 * 1024 {
            return Err("invalid".into());
        }
        let status = self.reviewed(index).await?;
        if status.truncated {
            return Err("tooLarge".into());
        }
        if status.files.iter().any(|f| f.unstaged == "U") {
            return Err("conflict".into());
        }
        if !status.files.iter().any(|f| !f.staged.is_empty()) {
            return Err("changed".into());
        }
        self.write_git(&["commit", "--quiet", "-m", message]).await
    }
}

// Git's normal diff omits untracked files. Produce a unified patch from the same
// bounded read used by the editor without touching the index or running filters.
fn new_file(path: &str, bytes: &[u8]) -> Reply<Vec<u8>> {
    use std::fmt::Write as _;
    if bytes.contains(&0) {
        return Err("binary");
    }
    let text = str::from_utf8(bytes).map_err(|_| "binary")?;
    let name = |side: char| {
        let path = format!("{side}/{path}");
        if path.contains('"') || path.chars().any(char::is_control) {
            format!("{path:?}")
        } else {
            path
        }
    };
    let (a, b) = (name('a'), name('b'));
    let mut patch = format!("diff --git {a} {b}\nnew file mode 100644\n");
    if !text.is_empty() {
        let _ = write!(
            patch,
            "--- /dev/null\n+++ {b}\n@@ -0,0 +1,{} @@\n",
            text.lines().count()
        );
        for line in text.lines() {
            let _ = writeln!(patch, "+{line}");
        }
        if !text.ends_with('\n') {
            patch.push_str("\\ No newline at end of file\n");
        }
    }
    Ok(patch.into_bytes())
}
