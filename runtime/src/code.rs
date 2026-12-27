//! One worker per open checkout. During commit hooks, reads can start a
//! second worker. Language lookups run independently of both.

use std::{
    collections::HashMap,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, LazyLock, Weak},
    time::Duration,
};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
#[cfg(windows)]
use kodosi_os::process::{Helper as Process, spawn_helper as spawn_worker};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{ChildStdin, ChildStdout, Command},
    sync::{Mutex, mpsc, watch},
};
use tokio_util::sync::CancellationToken;

use crate::{pipe::PipeEnds, text::Text};

mod language;
mod worker;
pub(crate) use worker::prepare_reveal;

pub(crate) const MAX_FRAME: usize = 8 * 1024 * 1024;
// Only on the private host-to-worker pipe, outside the range of valid sizes.
const DURING_COMMIT: u32 = 1 << 31;
const MOST_ROOTS: usize = 8;
const LANES: usize = 3;
#[derive(Default)]
struct Slot {
    worker: Mutex<Option<Worker>>,
    navigation: Mutex<Option<Worker>>,
    commit: Mutex<Option<Worker>>,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Read,
    Save,
    Stage,
    Commit,
    Jump,
}

impl Operation {
    fn of(op: &str) -> Self {
        match op {
            "save" => Self::Save,
            "stage" | "unstage" => Self::Stage,
            "commitStaged" => Self::Commit,
            "jump" => Self::Jump,
            _ => Self::Read,
        }
    }

    /// Keep a Git hook alive until it has restored any unstaged changes.
    fn git_write(self) -> bool {
        matches!(self, Self::Stage | Self::Commit)
    }

    fn lane(self) -> usize {
        match self {
            Self::Jump => 1,
            Self::Commit => 2,
            _ => 0,
        }
    }
}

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

struct Worker {
    _process: Process,
    viewer: Weak<()>,
    search_path: Option<OsString>,
    input: ChildStdin,
    output: ChildStdout,
}

impl Worker {
    fn start(folder: &Path, search_path: Option<OsString>, viewer: Weak<()>) -> io::Result<Self> {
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
        mut inbox: mpsc::Receiver<Vec<u8>>,
        answers: mpsc::Sender<Vec<u8>>,
    ) {
        let view = Viewer {
            id: Arc::new(()),
            path: self.path.clone(),
            slot,
            answers,
            leaving: CancellationToken::new(),
        };
        let mut jobs = FuturesUnordered::new();
        let route = async {
            let mut active = [false; LANES];
            loop {
                tokio::select! {
                    biased;
                    Some(lane) = jobs.next(), if !jobs.is_empty() => active[lane] = false,
                    next = inbox.recv() => {
                        let Some(request) = next.and_then(Request::parse) else { break };
                        let lane = request.op.lane();
                        if active[lane] {
                            break;
                        }
                        active[lane] = true;
                        let view = &view;
                        jobs.push(async move {
                            view.handle(request).await;
                            lane
                        });
                    }
                }
            }
        };
        tokio::select! {
            biased;
            _ = view.answers.closed() => (),
            () = view.slot.stopped.cancelled() => (),
            _ = self.while_here(route) => (),
        }
        // Cancel queued work and navigation. Once a Git hook or save has
        // started, finish it on the original checkout even after disconnect.
        view.leaving.cancel();
        if let Ok(mut server) = view.slot.navigation.try_lock() {
            server.take_if(|worker| worker.viewer.ptr_eq(&Arc::downgrade(&view.id)));
        }
        while jobs.next().await.is_some() {}
    }
}

struct Request {
    frame: Vec<u8>,
    id: u64,
    op: Operation,
}

impl Request {
    fn parse(frame: Vec<u8>) -> Option<Self> {
        #[derive(Deserialize)]
        struct Header<'a> {
            id: u64,
            op: &'a str,
        }
        if !(1..=MAX_FRAME).contains(&frame.len()) {
            return None;
        }
        let Header { id, op } = serde_json::from_slice(&frame).ok()?;
        Some(Self {
            id,
            op: Operation::of(op),
            frame,
        })
    }
}

struct Viewer {
    id: Arc<()>,
    path: PathBuf,
    slot: Arc<Slot>,
    answers: mpsc::Sender<Vec<u8>>,
    leaving: CancellationToken,
}

impl Viewer {
    async fn handle(&self, request: Request) {
        let viewer = Arc::downgrade(&self.id);
        let jump = request.op == Operation::Jump;
        let commit = request.op == Operation::Commit;
        let next = async {
            let room = self.answers.reserve().await.ok()?;
            let mut held = if jump {
                self.slot.navigation.lock().await
            } else {
                self.slot.worker.lock().await
            };
            // A server can cache an unsaved overlay. Only its original viewer
            // may reuse it, even when two people share the same checkout.
            if jump {
                held.take_if(|worker| !worker.viewer.ptr_eq(&viewer));
            }
            // The ordinary lock serializes the start of every mutation.
            // Move its worker into the commit slot while a hook runs. The
            // next read can start a replacement without waiting for Git.
            let mut committing = false;
            if !jump {
                match self.slot.commit.try_lock() {
                    Ok(mut reserved) if commit => {
                        *reserved = held.take();
                        held = reserved;
                    }
                    Ok(_) => (),
                    Err(_) if request.op == Operation::Read => committing = true,
                    Err(_) => {
                        room.send(
                            format!(r#"{{"id":{},"error":"committing"}}"#, request.id).into_bytes(),
                        );
                        return None;
                    }
                }
            }
            let path = if held.is_none() {
                crate::agents::tool_path(false).await
            } else {
                None
            };
            Some((room, held, path, committing))
        };
        let Some((room, mut held, path, committing)) = (tokio::select! {
            biased;
            () = self.leaving.cancelled() => return,
            work = next => work,
        }) else {
            return;
        };
        // The worker may have failed for a different viewer while we
        // were waiting on this lock. Do not retry their uncertain write.
        if self.slot.stopped.is_cancelled() || self.answers.is_closed() {
            return;
        }
        let work = async {
            let mut worker = match held.take() {
                Some(worker) => worker,
                None => Worker::start(&self.path, path, viewer)?,
            };
            let answer = if jump {
                tokio::time::timeout(
                    Duration::from_secs(150),
                    worker.jump(&self.path, &request.frame),
                )
                .await??
            } else if request.op.git_write() {
                #[cfg(unix)]
                {
                    worker._process.writing = true;
                }
                let response = worker.transfer(&request.frame, false).await?;
                #[cfg(unix)]
                {
                    worker._process.writing = false;
                }
                response
            } else {
                tokio::time::timeout(
                    Duration::from_secs(60),
                    worker.transfer(&request.frame, committing),
                )
                .await??
            };
            if !commit {
                *held = Some(worker);
            } else if let Ok(mut home) = self.slot.worker.try_lock()
                && home.is_none()
            {
                *home = Some(worker);
            }
            Ok::<_, io::Error>(answer)
        };
        let outcome = tokio::select! {
            biased;
            () = self.leaving.cancelled(), if jump => return,
            result = work => result,
        };
        match outcome {
            // A write can finish after the session has moved elsewhere.
            Ok(_) if self.leaving.is_cancelled() => (),
            Ok(reply) => room.send(reply),
            Err(_) if jump || committing => {
                room.send(format!(r#"{{"id":{},"error":"busy"}}"#, request.id).into_bytes())
            }
            Err(error) => {
                tracing::warn!(%error, "code worker stopped");
                self.slot.stopped.cancel();
            }
        }
    }
}

pub(crate) async fn open(folder: watch::Receiver<PathBuf>) -> Result<PipeEnds, Text> {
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
    // Reserve room for one ordinary request, one commit and one jump.
    let (sender, inbox) = mpsc::channel(LANES);
    let (answers, receiver) = mpsc::channel(LANES);
    tokio::spawn(checkout.run(slot, inbox, answers));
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
    async fn no_viewer_can_write_during_a_commit_hooks_temporary_stash() {
        let root = tempfile::tempdir().unwrap();
        let (_folder, path) = watch::channel(root.path().to_owned());
        let slot = Arc::new(Slot::default());
        let _commit = slot.commit.lock().await;
        let (sender, inbox) = mpsc::channel(LANES);
        let (answers, mut replies) = mpsc::channel(LANES);
        let checkout = Checkout::new(path).await.unwrap();
        let task = tokio::spawn(checkout.run(slot.clone(), inbox, answers));
        for (id, op) in ["save", "stage", "unstage", "commitStaged"]
            .iter()
            .enumerate()
        {
            let frame = serde_json::json!({"id": id, "op": op});
            sender.send(frame.to_string().into_bytes()).await.unwrap();
            let reply: serde_json::Value =
                serde_json::from_slice(&replies.recv().await.unwrap()).unwrap();
            assert_eq!(reply, serde_json::json!({"id": id, "error":"committing"}));
        }
        drop(sender);
        task.await.unwrap();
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
            let task = tokio::spawn(checkout.run(slot.clone(), rx, answers));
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
