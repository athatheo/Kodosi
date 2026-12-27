//! Asks Git on this computer, with an end to how much it answers.

use std::{path::Path, process::Stdio, time::Duration};

use tokio::io::AsyncReadExt as _;

use crate::{Error, Result};

const COMMAND_BYTES: usize = 64 * 1024;

pub(crate) async fn origin(folder: &Path) -> Option<String> {
    tokio::time::timeout(
        Duration::from_secs(3),
        run(folder, &["remote", "get-url", "origin"]),
    )
    .await
    .ok()?
    .ok()
    .filter(|remote| !remote.is_empty())
}

/// Single lines of Git metadata. Spaces can be part of a path.
pub(crate) async fn run(directory: &Path, args: &[&str]) -> Result<String> {
    let mut bytes = read(directory, args, COMMAND_BYTES).await?;
    if bytes.len() > COMMAND_BYTES {
        return Err(Error::Invalid("Git output exceeds its limit.".into()));
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    String::from_utf8(bytes).map_err(|_| Error::Invalid("Git output is not UTF-8.".into()))
}

/// Read-only previews must not start a checkout's configured monitor.
pub(crate) async fn inspect(directory: &Path, args: &[&str], most: usize) -> Result<Vec<u8>> {
    let args = [&["--literal-pathspecs"][..], PREVIEW, args].concat();
    read(directory, &args, most).await
}

const PREVIEW: &[&str] = &["--no-pager", "-c", "core.fsmonitor=false"];

/// Only for path patterns supplied by Kodosi. Paths from a viewer or a
/// checkout go through `inspect`, which treats them literally.
pub(crate) async fn inspect_globs(directory: &Path, args: &[&str], most: usize) -> Result<Vec<u8>> {
    let args = [PREVIEW, args].concat();
    read(directory, &args, most).await
}

/// Return one extra byte on overflow so callers can distinguish a partial preview.
pub(crate) async fn read(directory: &Path, args: &[&str], most: usize) -> Result<Vec<u8>> {
    let unavailable = || Error::Refused(text!("Git is not available on this computer."));
    let mut git = kodosi_os::process::spawn_helper(
        tokio::process::Command::new("git")
            .arg("-C")
            .arg(directory)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|_| unavailable())?;
    let stdout = git.child.stdout.take().ok_or_else(unavailable)?;
    let mut stderr = git.child.stderr.take().ok_or_else(unavailable)?;
    let mut output = Vec::new();
    let mut complaint = Vec::new();
    // Drain both pipes in the lifetime of this command, including when cancelled.
    tokio::try_join!(
        async {
            stdout
                .take(most as u64 + 1)
                .read_to_end(&mut output)
                .await?;
            if output.len() > most {
                drop(git.start_kill());
            }
            Ok::<_, std::io::Error>(())
        },
        async {
            (&mut stderr)
                .take(COMMAND_BYTES as u64)
                .read_to_end(&mut complaint)
                .await?;
            tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await
        }
    )?;
    let status = git.wait().await?;
    if status.success() || output.len() > most {
        return Ok(output);
    }
    let message = String::from_utf8_lossy(&complaint);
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

// Git's normal diff omits untracked files. Format the caller's bounded read
// without touching the index or running checkout filters.
pub(crate) fn append_new_file(patch: &mut String, path: &str, text: &str, lines: u32) {
    use std::fmt::Write as _;
    if !patch.is_empty() && !patch.ends_with('\n') {
        patch.push('\n');
    }
    let name = |side: char| {
        let path = format!("{side}/{path}");
        if path.contains(['"', '\\']) || path.chars().any(char::is_control) {
            format!("{path:?}")
        } else {
            path
        }
    };
    let (a, b) = (name('a'), name('b'));
    let _ = writeln!(patch, "diff --git {a} {b}\nnew file mode 100644");
    if !text.is_empty() {
        let _ = write!(patch, "--- /dev/null\n+++ {b}\n@@ -0,0 +1,{lines} @@\n");
        for line in text.lines() {
            let _ = writeln!(patch, "+{line}");
        }
        if !text.ends_with('\n') {
            patch.push_str("\\ No newline at end of file\n");
        }
    }
}
