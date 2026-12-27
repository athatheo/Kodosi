//! Process lifetime and framed I/O for one isolated Code worker.
use std::{ffi::OsString, io, path::Path, process::Stdio, sync::Weak, time::Duration};

#[cfg(windows)]
use kodosi_os::process::{Helper as Process, spawn_helper as spawn_worker};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{ChildStdin, ChildStdout, Command},
};

use super::{DURING_COMMIT, MAX_FRAME, Operation, Request};

// A runtime shutdown can drop the worker before a Git hook finishes.
// On Unix the closed input pipe must reach its write cleanup path first.
// Windows keeps the existing process job for all descendants.
#[cfg(unix)]
struct Process {
    child: tokio::process::Child,
    writing: bool,
}

#[cfg(unix)]
fn spawn_worker(command: &mut Command) -> io::Result<Process> {
    kodosi_os::process::without_terminal(command.as_std_mut());
    Ok(Process {
        child: command.spawn()?,
        writing: false,
    })
}

#[cfg(unix)]
impl Drop for Process {
    fn drop(&mut self) {
        if !self.writing {
            drop(self.child.start_kill());
        }
    }
}

pub(super) struct Worker {
    _process: Process,
    pub(super) viewer: Weak<()>,
    search_path: Option<OsString>,
    input: ChildStdin,
    output: ChildStdout,
}

impl Worker {
    pub(super) fn start(
        folder: &Path,
        search_path: Option<OsString>,
        viewer: Weak<()>,
    ) -> io::Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        if let Some(path) = &search_path {
            command.env("PATH", path);
        }
        let mut process = spawn_worker(
            command
                .arg("internal-code")
                .current_dir(folder)
                .env("TOKIO_WORKER_THREADS", "2")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        )?;
        let missing = || io::Error::other("missing code worker pipe");
        Ok(Self {
            input: process.child.stdin.take().ok_or_else(missing)?,
            output: process.child.stdout.take().ok_or_else(missing)?,
            _process: process,
            viewer,
            search_path,
        })
    }

    pub(super) async fn exchange(
        &mut self,
        root: &Path,
        request: &Request,
        committing: bool,
    ) -> io::Result<Vec<u8>> {
        if request.op == Operation::Jump {
            tokio::time::timeout(Duration::from_secs(150), self.jump(root, &request.frame)).await?
        } else if request.op.git_write() {
            #[cfg(unix)]
            {
                self._process.writing = true;
            }
            let response = self.transfer(&request.frame, false).await?;
            #[cfg(unix)]
            {
                self._process.writing = false;
            }
            Ok(response)
        } else {
            tokio::time::timeout(
                Duration::from_secs(60),
                self.transfer(&request.frame, committing),
            )
            .await?
        }
    }

    async fn jump(&mut self, path: &Path, frame: &[u8]) -> io::Result<Vec<u8>> {
        #[derive(Deserialize)]
        struct Answer<'a> {
            #[serde(borrow)]
            error: Option<&'a str>,
        }
        let reply = self.transfer(frame, false).await?;
        if serde_json::from_slice::<Answer>(&reply)?.error == Some("noServer") {
            let fresh = crate::agents::tool_path(true).await;
            if fresh != self.search_path {
                *self = Self::start(path, fresh, self.viewer.clone())?;
                return self.transfer(frame, false).await;
            }
        }
        Ok(reply)
    }

    async fn transfer(&mut self, frame: &[u8], committing: bool) -> io::Result<Vec<u8>> {
        let flags = if committing { DURING_COMMIT } else { 0 };
        self.input.write_u32_le(frame.len() as u32 | flags).await?;
        self.input.write_all(frame).await?;
        let size = self.output.read_u32_le().await? as usize;
        if !(1..=MAX_FRAME).contains(&size) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; size];
        self.output.read_exact(&mut bytes).await?;
        Ok(bytes)
    }
}
