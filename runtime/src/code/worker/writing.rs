//! A write hook can temporarily remove unstaged changes and put them back
//! before returning. Drain all output and wait for Git even if the viewer left.

use std::{
    io,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use kodosi_os::process::{Helper, spawn_helper};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _},
    process::Command,
};

use super::{Answer, Failure, Folder};

const TAIL: usize = 4096;

impl Folder {
    pub(super) async fn write_git(&self, args: &[&str]) -> Answer {
        self.check()?;
        if !self.is_git() {
            return Err("git".into());
        }
        let mut git = spawn_helper(
            Command::new("git")
                .arg("-C")
                .arg(&self.root)
                .args(args)
                .env_remove("GIT_LITERAL_PATHSPECS")
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped()),
        )
        .map_err(|_| "git")?;
        let stderr = git.child.stderr.take().ok_or("git")?;
        let mut tail = Vec::with_capacity(TAIL);
        let status = {
            let draining = drain(stderr, &mut tail);
            let waiting = self.wait_for_git(&mut git);
            tokio::pin!(draining, waiting);
            tokio::select! {
                status = &mut waiting => {
                    // A hook can leave another process holding the pipe. Only
                    // limit the tail read after Git itself has already exited.
                    drop(tokio::time::timeout(Duration::from_secs(1),draining).await);
                    status
                }
                () = &mut draining => waiting.await,
            }
        }
        .map_err(|_| "offline")?;
        if self.host_gone.is_cancelled() {
            return Err("offline".into());
        }
        if !status.success() {
            return Err(Failure {
                code: "git",
                detail: diagnostic(&tail),
            });
        }
        // A failed refresh must never imply that the write can be repeated.
        self.status().await.map_err(|_| "offline".into())
    }

    async fn wait_for_git(&self, git: &mut Helper) -> io::Result<ExitStatus> {
        tokio::select! {
            status = git.wait() => return status,
            () = self.host_gone.cancelled() => (),
        }
        // Give hooks time to restore temporary stashes on their own. Never
        // put a deadline on a commit while its host is still alive.
        if let Ok(status) = tokio::time::timeout(Duration::from_secs(30), git.wait()).await {
            return status;
        }
        #[cfg(unix)]
        if let Some(leader) = git.child.id() {
            kodosi_os::process::end_group(leader, false);
            // Keep the leader unreaped so the group ID cannot be reused.
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        drop(git.start_kill());
        tokio::time::timeout(Duration::from_secs(1), git.wait()).await?
    }
}

async fn drain(mut stream: impl AsyncRead + Unpin, tail: &mut Vec<u8>) {
    let mut buffer = [0; TAIL];
    while let Ok(size) = stream.read(&mut buffer).await {
        if size == 0 {
            break;
        }
        tail.drain(..(tail.len() + size).saturating_sub(TAIL));
        tail.extend_from_slice(&buffer[..size]);
    }
}

fn diagnostic(tail: &[u8]) -> String {
    let output = String::from_utf8_lossy(tail);
    let mut chars = output.chars().peekable();
    let mut text = String::new();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.next_if_eq(&'[').is_some() {
            chars.find(|c| ('@'..='~').contains(c));
        } else if c == '\n' || !crate::text::is_hidden(c) {
            text.push(c);
        }
    }
    let text = text.trim();
    text[text.ceil_char_boundary(text.len().saturating_sub(TAIL))..].to_owned()
}
