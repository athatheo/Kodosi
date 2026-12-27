//! One disposable repository worker per open checkout. The host routes bounded
//! messages. Git, file I/O and language tools run in the child, away from sessions.

use std::{
    collections::HashMap,
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, LazyLock, Weak},
    time::Duration,
};

use kodosi_os::process::{Helper, spawn_helper};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{ChildStdin, ChildStdout, Command},
    sync::{Mutex, mpsc, watch},
};
use tokio_util::sync::CancellationToken;

use crate::{pipe::PipeEnds, text::Text};

mod language;
mod tools;
mod worker;
pub(crate) use worker::prepare_reveal;

pub(crate) const MAX_FRAME: usize = 8 * 1024 * 1024;
const MOST_ROOTS: usize = 8;
#[derive(Default)]
struct Slot {
    worker: Mutex<Option<Worker>>,
    stopped: CancellationToken,
}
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

/// Killing a Git hook mid-flight can leave unstaged files in a temporary
/// stash. Only apply the watchdog to requests that cannot run write hooks.
fn git_write(op: &str) -> bool {
    matches!(op, "stage" | "unstage" | "commitStaged")
}

struct Worker {
    _process: Helper,
    input: ChildStdin,
    output: ChildStdout,
}

impl Worker {
    fn start(folder: &Path, tools: &Path, search_path: Option<&OsStr>) -> io::Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        if let Some(path) = search_path {
            command.env("PATH", path);
        }
        let mut process = spawn_helper(
            command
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
        #[derive(Deserialize)]
        struct Header<'a> {
            op: &'a str,
        }
        let Header { op } = serde_json::from_slice(frame)?;
        let transfer = self.transfer(frame);
        if git_write(op) {
            transfer.await
        } else {
            tokio::time::timeout(Duration::from_secs(60), transfer).await?
        }
    }

    async fn transfer(&mut self, frame: &[u8]) -> io::Result<Vec<u8>> {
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

/// A pipe stays with its original checkout. Looking up the root may involve a
/// network mount, so keep the terminal and canvas tasks out of that lookup.
pub(crate) async fn resolve(folder: PathBuf) -> Option<PathBuf> {
    tokio::task::spawn_blocking(move || root(&folder))
        .await
        .ok()?
        .ok()
}

struct Checkout {
    path: PathBuf,
    folder: watch::Receiver<PathBuf>,
}

impl Checkout {
    async fn new(mut folder: watch::Receiver<PathBuf>) -> Option<Self> {
        let start = folder.borrow_and_update().clone();
        Some(Self {
            path: resolve(start).await?,
            folder,
        })
    }

    /// Check for a move both while waiting for work and while queued behind
    /// another viewer. A move inside a checkout does not disturb an open file.
    async fn while_here<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                biased;
                changed = self.folder.changed() => {
                    changed.ok()?;
                    let here = self.folder.borrow_and_update().clone();
                    if resolve(here).await? != self.path {
                        return None;
                    }
                }
                ready = &mut work => return Some(ready),
            }
        }
    }

    async fn run(
        mut self,
        slot: Arc<Slot>,
        tools: PathBuf,
        mut inbox: mpsc::Receiver<Vec<u8>>,
        answers: mpsc::Sender<Vec<u8>>,
    ) {
        loop {
            let next = async {
                let frame = inbox.recv().await?;
                if !(1..=MAX_FRAME).contains(&frame.len()) {
                    return None;
                }
                let room = answers.reserve().await.ok()?;
                let held = slot.worker.lock().await;
                let path = if held.is_none() {
                    crate::agents::tool_path().await
                } else {
                    None
                };
                Some((frame, room, held, path))
            };
            let (frame, room, mut held, search_path) = tokio::select! {
                biased;
                _ = answers.closed() => break,
                () = slot.stopped.cancelled() => break,
                ready = self.while_here(next) => match ready.flatten() {
                    Some(work) => work,
                    None => break,
                }
            };
            if answers.is_closed() || slot.stopped.is_cancelled() {
                break;
            }
            let mut worker = match held
                .take()
                .map(Ok)
                .unwrap_or_else(|| Worker::start(&self.path, &tools, search_path.as_deref()))
            {
                Ok(worker) => worker,
                Err(error) => {
                    tracing::warn!(%error, "could not start code worker");
                    slot.stopped.cancel();
                    break;
                }
            };
            // Once sent, finish this operation on the original checkout even if the
            // viewer leaves. Never inject an uncertain write into a fresh process.
            let Ok(reply) = worker.exchange(&frame).await else {
                slot.stopped.cancel();
                break;
            };
            *held = Some(worker);
            drop(held);
            if self.while_here(std::future::ready(())).await.is_none() {
                break;
            }
            room.send(reply);
        }
    }
}

pub(crate) async fn open(
    folder: watch::Receiver<PathBuf>,
    tools: PathBuf,
) -> Result<PipeEnds, Text> {
    let checkout = Checkout::new(folder)
        .await
        .ok_or_else(|| text!("The session of this canvas closed."))?;
    let slot = {
        let mut active = ACTIVE.lock().await;
        active.retain(|_, entry| entry.upgrade().is_some_and(|s| !s.stopped.is_cancelled()));
        if let Some(slot) = active.get(&checkout.path).and_then(Weak::upgrade) {
            slot
        } else {
            if active.len() >= MOST_ROOTS {
                return Err(text!("The canvas is busy. Try again in a moment."));
            }
            let slot = Arc::new(Slot::default());
            active.insert(checkout.path.clone(), Arc::downgrade(&slot));
            slot
        }
    };
    // The page waits for each reply. A slow viewer must not accumulate buffers
    // or hold another viewer's checkout while waiting for its own queue.
    let (sender, inbox) = mpsc::channel(1);
    let (answers, receiver) = mpsc::channel(1);
    tokio::spawn(checkout.run(slot, tools, inbox, answers));
    Ok(PipeEnds { sender, receiver })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_move_out_of_the_checkout_disarms_queued_work() {
        let one = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(one.path().join(".git")).unwrap();
        let nested = one.path().join("src");
        std::fs::create_dir(&nested).unwrap();
        let (sender, folder) = watch::channel(one.path().to_owned());
        let mut checkout = Checkout::new(folder).await.unwrap();
        sender.send_replace(nested);
        assert!(checkout.while_here(std::future::ready(())).await.is_some());
        let lock = Mutex::new(());
        let held = lock.lock().await;
        let mut waiting = std::pin::pin!(checkout.while_here(lock.lock()));
        assert!(futures_util::poll!(&mut waiting).is_pending());
        sender.send_replace(other.path().to_owned());
        drop(held);
        assert!(waiting.await.is_none());
    }

    #[tokio::test]
    async fn a_failed_worker_retires_all_attachments_before_another_write() {
        let dir = tempfile::tempdir().unwrap();
        let (_sender, folder) = watch::channel(dir.path().to_owned());
        let slot = Arc::new(Slot::default());
        let held = slot.worker.lock().await;
        let mut pages = Vec::new();
        for _ in 0..2 {
            let checkout = Checkout::new(folder.clone()).await.unwrap();
            let (tx, rx) = mpsc::channel(1);
            let (answers, receiver) = mpsc::channel(1);
            let task = tokio::spawn(checkout.run(slot.clone(), dir.path().to_owned(), rx, answers));
            tx.send(br#"{"id":2,"op":"commitStaged","index":"old","message":"old"}"#.to_vec())
                .await
                .unwrap();
            pages.push((tx, receiver, task));
        }
        slot.stopped.cancel();
        drop(held);
        for (tx, mut rx, task) in pages {
            task.await.unwrap();
            assert!(tx.is_closed());
            assert!(rx.recv().await.is_none());
        }
    }
}
