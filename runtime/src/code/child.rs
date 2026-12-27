//! Process lifetime and framed I/O for one isolated Code worker.
use std::{ffi::OsString, io, path::Path, process::Stdio, sync::Weak, time::Duration};

#[cfg(windows)]
use kodosi_os::process::{Helper as Process, spawn_helper as spawn_worker};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{ChildStdin, ChildStdout, Command},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

use super::{Access, DURING_COMMIT, MAX_FRAME, Request};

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
    input: ChildStdin,
    output: ChildStdout,
}

impl Worker {
    /// Discard a partial read. On Unix, closing stdin lets the worker drop
    /// its own Git and language server process groups. Bound that grace
    /// period in case it is stuck in a filesystem call. Windows closes the job.
    pub(super) fn abandon(self) {
        #[cfg(unix)]
        {
            drop(self.input);
            drop(self.output);
            let mut process = self._process;
            tokio::spawn(async move {
                drop(tokio::time::timeout(Duration::from_secs(1), process.child.wait()).await);
            });
        }
    }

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
        })
    }

    pub(super) async fn exchange(
        &mut self,
        answers: &mpsc::Sender<Vec<u8>>,
        request: &Request,
        committing: bool,
    ) -> io::Result<Vec<u8>> {
        if let Some(cancel) = &request.cancel {
            tokio::time::timeout(
                Duration::from_secs(110),
                self.jump(answers, &request.frame, cancel),
            )
            .await?
        } else if request.op.access() == Access::GitWrite {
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

    async fn jump(
        &mut self,
        answers: &mpsc::Sender<Vec<u8>>,
        frame: &[u8],
        stop: &CancellationToken,
    ) -> io::Result<Vec<u8>> {
        #[derive(Deserialize)]
        struct Answer<'a> {
            #[serde(borrow)]
            event: Option<&'a str>,
        }
        self.write(frame, false).await?;
        // A provisional list never releases the navigation lane. Consume the
        // terminal reply even after cancellation, preserving frame boundaries.
        let replies = async {
            let first = Self::read(&mut self.output).await?;
            if serde_json::from_slice::<Answer>(&first)?.event != Some("matches") {
                return Ok(first);
            }
            drop(answers.try_send(first));
            Self::read(&mut self.output).await
        };
        tokio::pin!(replies);
        tokio::select! {
            reply = &mut replies => reply,
            () = stop.cancelled() => {
                // Zero is reserved for cancellation on this private pipe.
                self.input.write_u32_le(0).await?;
                replies.await
            }
        }
    }

    async fn transfer(&mut self, frame: &[u8], committing: bool) -> io::Result<Vec<u8>> {
        self.write(frame, committing).await?;
        Self::read(&mut self.output).await
    }

    async fn write(&mut self, frame: &[u8], committing: bool) -> io::Result<()> {
        let flags = if committing { DURING_COMMIT } else { 0 };
        self.input.write_u32_le(frame.len() as u32 | flags).await?;
        self.input.write_all(frame).await
    }

    async fn read(output: &mut ChildStdout) -> io::Result<Vec<u8>> {
        let size = output.read_u32_le().await? as usize;
        if !(1..=MAX_FRAME).contains(&size) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; size];
        output.read_exact(&mut bytes).await?;
        Ok(bytes)
    }
}
