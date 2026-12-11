#[cfg(feature = "host")]
use std::{
    ffi::OsStr,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{Error, Result};

#[cfg(feature = "host")]
const REMOVAL_LIMIT: Duration = Duration::from_secs(5);
#[cfg(feature = "host")]
const MOST_NEW_FILES: usize = 200;
#[cfg(feature = "host")]
const MOST_NEW_FILE_BYTES: u64 = 1024 * 1024;
#[cfg(feature = "host")]
const MOST_DIFF_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeChanges {
    pub added: u32,
    pub removed: u32,
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Worktree {
    pub path: PathBuf,
    repository: PathBuf,
    branch: String,
    base: String,
}

#[cfg(feature = "host")]
pub(crate) fn repository(directory: &Path) -> Option<&Path> {
    directory
        .ancestors()
        .find(|folder| folder.join(".git").exists())
}

#[cfg(feature = "host")]
pub(crate) fn main_repository(directory: &Path) -> Option<PathBuf> {
    let found = repository(directory)?;
    let root = kodosi_os::fs::canonicalize(found).ok()?;
    let dot_git = root.join(".git");
    let metadata = std::fs::metadata(&dot_git).ok()?;
    let resolved = if metadata.is_dir() {
        root
    } else if metadata.is_file()
        && let Some(main) = linked_main_repository(&root, &dot_git)
    {
        main
    } else {
        root
    };
    crate::terminal::is_valid_folder(&resolved.to_string_lossy()).then_some(resolved)
}

#[cfg(feature = "host")]
fn linked_main_repository(root: &Path, dot_git: &Path) -> Option<PathBuf> {
    let content = read_small_text(dot_git)?;
    let raw_gitdir = content.trim().strip_prefix("gitdir:")?.trim();
    if raw_gitdir.is_empty() {
        return None;
    }
    let gitdir_path = Path::new(raw_gitdir);
    let gitdir = if gitdir_path.is_absolute() {
        kodosi_os::fs::canonicalize(gitdir_path).ok()?
    } else {
        kodosi_os::fs::canonicalize(&root.join(gitdir_path)).ok()?
    };
    if !gitdir.is_dir() {
        return None;
    }
    let common_raw = read_small_text(&gitdir.join("commondir"))?;
    let common_raw = common_raw.trim();
    if common_raw.is_empty() {
        return None;
    }
    let common_path = Path::new(common_raw);
    let common = if common_path.is_absolute() {
        kodosi_os::fs::canonicalize(common_path).ok()?
    } else {
        kodosi_os::fs::canonicalize(&gitdir.join(common_path)).ok()?
    };
    if !common.is_dir() || common.file_name() != Some(OsStr::new(".git")) {
        return None;
    }
    let parent = common.parent()?.to_path_buf();
    parent.is_dir().then_some(parent)
}

#[cfg(feature = "host")]
fn read_small_text(path: &Path) -> Option<String> {
    // Refuse FIFOs/devices so an untrusted .git or commondir path can never block a worker thread.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(4096).read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

pub(crate) fn check_branch_text(name: &str) -> Result<()> {
    let plain = !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/'))
        && !name.starts_with(['-', '/', '.'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//");
    plain.ok_or_else(|| {
        Error::Refused(text!(
            "Use letters, numbers, dots, dashes and slashes in a branch name."
        ))
    })
}

#[cfg(feature = "host")]
pub(crate) async fn create(
    directory: &Path,
    branch: &str,
    place: Option<&Path>,
) -> Result<Worktree> {
    check_branch_text(branch)?;
    git(directory, &["check-ref-format", "--branch", branch]).await?;
    let folder = git(directory, &["rev-parse", "--show-toplevel"])
        .await
        .map(PathBuf::from)
        .map_err(|_| Error::Refused(text!("This folder is not in a Git repository.")))?;
    let base = git(&folder, &["rev-parse", "--verify", "HEAD"])
        .await
        .map_err(|_| Error::Refused(text!("Make a first commit before you start a branch.")))?;
    let repository = main_folder(&folder).await.unwrap_or_else(|| folder.clone());
    let name = repository
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::Refused(text!("The repository folder has no name.")))?;
    let name = format!("{name}-{}", branch.replace('/', "-"));
    let path = place
        .or_else(|| repository.parent())
        .ok_or_else(|| Error::Refused(text!("The repository has no folder beside it.")))?
        .join(&name);
    if tokio::fs::try_exists(&path).await? {
        return Err(Error::Refused(text!(
            "The folder {name} is there already. Use another branch name.",
            name = &name
        )));
    }
    let reference = format!("refs/heads/{branch}");
    if git(&folder, &["rev-parse", "--verify", "--quiet", &reference])
        .await
        .is_ok()
    {
        return Err(Error::Refused(text!(
            "The branch {branch} is there already. Use another name.",
            branch = branch
        )));
    }
    let target = path
        .to_str()
        .ok_or_else(|| Error::Invalid("The branch folder is not UTF-8.".to_owned()))?;
    git(&folder, &["worktree", "add", "-b", branch, target]).await?;
    let (path, repository) = tokio::task::spawn_blocking(move || {
        Ok::<_, std::io::Error>((
            kodosi_os::fs::canonicalize(&path)?,
            kodosi_os::fs::canonicalize(&repository).unwrap_or(repository),
        ))
    })
    .await
    .map_err(std::io::Error::from)??;
    Ok(Worktree {
        path,
        repository,
        branch: branch.to_owned(),
        base,
    })
}

#[cfg(feature = "host")]
impl Worktree {
    pub(crate) async fn changes(&self) -> Result<Option<WorktreeChanges>> {
        let counts = git(
            &self.path,
            &[
                "diff",
                "--numstat",
                "--no-renames",
                "--no-ext-diff",
                &self.base,
            ],
        )
        .await?;
        let (mut added, removed) = numstat(&counts);
        for file in self.new_files().await? {
            if let Some(text) = new_text(&file).await {
                added = added.saturating_add(line_count(&text));
            }
        }
        Ok((added > 0 || removed > 0).then_some(WorktreeChanges { added, removed }))
    }

    pub(crate) async fn diff(&self) -> Result<String> {
        let mut diff = git_at_most(
            &self.path,
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-renames",
                &self.base,
            ],
            MOST_DIFF_BYTES + 1,
        )
        .await?;
        for file in self.new_files().await? {
            if diff.len() >= MOST_DIFF_BYTES {
                break;
            }
            let (Some(text), Ok(name)) = (new_text(&file).await, file.strip_prefix(&self.path))
            else {
                continue;
            };
            if !diff.is_empty() {
                diff.push('\n');
            }
            diff.push_str(&new_file_diff(&name.to_string_lossy(), &text));
        }
        if diff.len() > MOST_DIFF_BYTES {
            let end = diff.floor_char_boundary(MOST_DIFF_BYTES);
            diff.truncate(end);
            diff.push_str("\n…");
        }
        Ok(diff)
    }

    async fn new_files(&self) -> Result<Vec<PathBuf>> {
        let listed = git(
            &self.path,
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )
        .await?;
        Ok(listed
            .split('\0')
            .filter(|name| !name.is_empty())
            .take(MOST_NEW_FILES)
            .map(|name| self.path.join(name))
            .collect())
    }
}

#[cfg(feature = "host")]
fn numstat(counts: &str) -> (u32, u32) {
    counts.lines().fold((0u32, 0u32), |(added, removed), line| {
        let mut columns = line.split('\t');
        let mut count = || {
            columns
                .next()
                .and_then(|column| column.parse::<u32>().ok())
                .unwrap_or(0)
        };
        let (more, fewer) = (count(), count());
        (added.saturating_add(more), removed.saturating_add(fewer))
    })
}

#[cfg(feature = "host")]
async fn new_text(file: &Path) -> Option<String> {
    let metadata = tokio::fs::symlink_metadata(file).await.ok()?;
    if !metadata.is_file() || metadata.len() > MOST_NEW_FILE_BYTES {
        return None;
    }
    let bytes = tokio::fs::read(file).await.ok()?;
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(feature = "host")]
fn line_count(text: &str) -> u32 {
    u32::try_from(text.lines().count()).unwrap_or(u32::MAX)
}

#[cfg(feature = "host")]
fn new_file_diff(name: &str, text: &str) -> String {
    let lines = line_count(text);
    let mut diff = format!(
        "diff --git a/{name} b/{name}\nnew file\n--- /dev/null\n+++ b/{name}\n@@ -0,0 +1,{lines} @@"
    );
    for line in text.lines() {
        diff.push_str("\n+");
        diff.push_str(line);
    }
    diff
}

#[cfg(feature = "host")]
async fn main_folder(folder: &Path) -> Option<PathBuf> {
    let common = git(
        folder,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .await
    .ok()
    .map(PathBuf::from)?;
    (common.file_name()? == ".git").then(|| common.parent().map(Path::to_path_buf))?
}

#[cfg(feature = "host")]
pub(crate) async fn remove_unchanged(worktree: Worktree) {
    if tokio::time::timeout(REMOVAL_LIMIT, remove(&worktree))
        .await
        .is_err()
    {
        tracing::debug!(branch = %worktree.branch, "branch folder was kept: Git was slow");
    }
}

#[cfg(feature = "host")]
async fn remove(worktree: &Worktree) {
    let reference = format!("refs/heads/{}", worktree.branch);
    let start = format!("{0}\n{0}", worktree.base);
    let unchanged = git(&worktree.path, &["status", "--porcelain", "--ignored"])
        .await
        .is_ok_and(|changes| changes.is_empty())
        && git(&worktree.path, &["rev-parse", "HEAD", &reference])
            .await
            .is_ok_and(|tips| tips == start);
    if !unchanged {
        return;
    }
    let Some(path) = worktree.path.to_str() else {
        return;
    };
    if let Err(error) = git(&worktree.repository, &["worktree", "remove", path]).await {
        tracing::debug!(%error, "unchanged worktree was kept");
        return;
    }
    if let Err(error) = git(&worktree.repository, &["branch", "-D", &worktree.branch]).await {
        tracing::debug!(%error, "unchanged branch was kept");
    }
}

#[cfg(feature = "host")]
async fn git(directory: &Path, arguments: &[&str]) -> Result<String> {
    git_at_most(directory, arguments, usize::MAX).await
}

#[cfg(feature = "host")]
async fn git_at_most(directory: &Path, arguments: &[&str], most: usize) -> Result<String> {
    use tokio::io::AsyncReadExt;
    let unavailable = || Error::Refused(text!("Git is not available on this computer."));
    let mut child = tokio::process::Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| unavailable())?;
    let (Some(printed), Some(mut complaint)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(unavailable());
    };
    let complaint = tokio::spawn(async move {
        let mut text = Vec::new();
        drop(complaint.read_to_end(&mut text).await);
        text
    });
    let mut output = Vec::new();
    printed
        .take(u64::try_from(most).map_or(u64::MAX, |most| most.saturating_add(1)))
        .read_to_end(&mut output)
        .await?;
    if output.len() > most {
        drop(child.start_kill());
        drop(child.wait().await);
        output.truncate(most);
        return Ok(String::from_utf8_lossy_owned(output));
    }
    let status = child.wait().await?;
    if status.success() {
        return Ok(String::from_utf8_lossy(&output).trim().to_owned());
    }
    let message = complaint.await.unwrap_or_default();
    let message = String::from_utf8_lossy(&message);
    Err(Error::Invalid(
        message
            .lines()
            .find_map(|line| {
                line.strip_prefix("fatal: ")
                    .or_else(|| line.strip_prefix("error: "))
            })
            .or_else(|| message.lines().last())
            .unwrap_or("Git refused the command.")
            .to_owned(),
    ))
}

#[cfg(all(test, feature = "host"))]
#[path = "worktree_tests.rs"]
mod tests;
