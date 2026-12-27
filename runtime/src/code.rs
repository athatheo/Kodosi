//! One disposable repository worker per open checkout. The host routes bounded
//! messages. Git, file I/O and language tools run in the child, away from sessions.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, LazyLock, Weak},
    time::Duration,
};

use kodosi_os::process::{Helper, spawn_helper};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{ChildStdin, ChildStdout, Command},
    sync::{Mutex, mpsc},
};

use crate::{pipe::PipeEnds, text::Text};

mod language;
mod tools;
mod worker;
pub(crate) use worker::file_version;

pub(crate) const MAX_FRAME: usize = 8 * 1024 * 1024;
const MOST_ROOTS: usize = 8;
type Slot = Mutex<Option<Worker>>;
static ACTIVE: LazyLock<Mutex<HashMap<PathBuf, Weak<Slot>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn root(folder: &Path) -> io::Result<PathBuf> {
    let path = kodosi_os::fs::canonicalize(folder)?;
    Ok(crate::worktree::repository(&path)
        .unwrap_or(&path)
        .to_owned())
}

pub(crate) async fn serve() -> crate::Result<()> {
    worker::serve(std::env::current_dir()?).await
}

struct Worker {
    _process: Helper,
    input: ChildStdin,
    output: ChildStdout,
}

impl Worker {
    fn start(folder: &Path, tools: &Path) -> io::Result<Self> {
        let mut process = spawn_helper(
            Command::new(std::env::current_exe()?)
                .arg("internal-code")
                .current_dir(folder)
                .env("TOKIO_WORKER_THREADS", "2")
                .env("KODOSI_CODE_TOOLS", tools)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        )?;
        let missing = || io::Error::other("missing code worker pipe");
        Ok(Self {
            input: process.child.stdin.take().ok_or_else(missing)?,
            output: process.child.stdout.take().ok_or_else(missing)?,
            _process: process,
        })
    }

    async fn exchange(&mut self, frame: &[u8]) -> io::Result<Vec<u8>> {
        self.input.write_u32_le(frame.len() as u32).await?;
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

pub(crate) async fn open(folder: PathBuf, tools: PathBuf) -> Result<PipeEnds, Text> {
    let path = tokio::task::spawn_blocking(move || root(&folder))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| text!("The session of this canvas closed."))?;
    let slot = {
        let mut active = ACTIVE.lock().await;
        active.retain(|_, entry| entry.strong_count() > 0);
        if let Some(slot) = active.get(&path).and_then(Weak::upgrade) {
            slot
        } else {
            if active.len() >= MOST_ROOTS {
                return Err(text!("The canvas is busy. Try again in a moment."));
            }
            let slot = Arc::new(Slot::default());
            active.insert(path.clone(), Arc::downgrade(&slot));
            slot
        }
    };
    let (sender, mut inbox) = mpsc::channel::<Vec<u8>>(4);
    let (answers, receiver) = mpsc::channel(2);
    tokio::spawn(async move {
        loop {
            let frame = tokio::select! {
                _ = answers.closed() => break,
                frame = inbox.recv() => match frame {
                    Some(bytes) if (1..=MAX_FRAME).contains(&bytes.len()) => bytes,
                    _ => break,
                }
            };
            let answer = {
                let mut held = slot.lock().await;
                if answers.is_closed() {
                    break;
                }
                let mut worker = match held
                    .take()
                    .map(Ok)
                    .unwrap_or_else(|| Worker::start(&path, &tools))
                {
                    Ok(worker) => worker,
                    Err(error) => {
                        tracing::warn!(%error, "could not start code worker");
                        break;
                    }
                };
                // On an uncertain result discard this stream and never repeat the write.
                let Ok(Ok(reply)) =
                    tokio::time::timeout(Duration::from_secs(60), worker.exchange(&frame)).await
                else {
                    break;
                };
                *held = Some(worker);
                reply
            };
            if answers.send(answer).await.is_err() {
                break;
            }
        }
    });
    Ok(PipeEnds { sender, receiver })
}
