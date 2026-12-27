//! A write hook can temporarily remove unstaged changes and put them back
//! before returning. Drain all output and wait for Git even if the viewer left.

use std::{process::Stdio, time::Duration};

use kodosi_os::process::spawn_helper;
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
            tokio::pin!(draining);
            tokio::select! {
                status = git.wait() => {
                    // A hook can leave another process holding the pipe. Only
                    // limit the tail read after Git itself has already exited.
                    drop(tokio::time::timeout(Duration::from_secs(1),draining).await);
                    status
                }
                () = &mut draining => git.wait().await,
            }
        }
        .map_err(|_| "offline")?;
        if !status.success() {
            return Err(Failure {
                code: "git",
                detail: diagnostic(&tail),
            });
        }
        // A failed refresh must never imply that the write can be repeated.
        self.status(None).await.map_err(|_| "offline".into())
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
