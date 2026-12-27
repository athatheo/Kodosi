//! One worker per open checkout. During commit hooks, reads can start a
//! second worker. Language lookups run independently of both.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Weak},
};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use serde::Deserialize;
use tokio::sync::{Mutex, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::{pipe::PipeEnds, text::Text};

mod changes;
mod child;
mod language;
mod worker;
use child::Worker;
use worker::Operation;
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
    changes: changes::Subscriptions,
}
static ACTIVE: LazyLock<Mutex<HashMap<PathBuf, Weak<Slot>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// An agent may edit files in folders nobody has expanded. Check Git when a
/// turn finishes in this checkout, without enumerating every directory or
/// creating a watcher for a session that has never opened Code.
pub(crate) fn turn_finished(directory: &str) {
    if ACTIVE.try_lock().is_ok_and(|slots| slots.is_empty()) {
        return;
    }
    let path = PathBuf::from(directory);
    tokio::spawn(async move {
        // The shell can report a link (for example /tmp on macOS). Only
        // resolve it if an active viewer needs the lookup. A network mount
        // must not stall the terminal or hold the checkout registry.
        if !refresh_viewers(&path).await
            && let Ok(Ok(actual)) =
                tokio::task::spawn_blocking(move || kodosi_os::fs::canonicalize(&path)).await
        {
            refresh_viewers(&actual).await;
        }
    });
}

/// The path is handled if a checkout matched or nobody is watching.
async fn refresh_viewers(directory: &Path) -> bool {
    let mut watching = false;
    let mut matched = false;
    for (root, entry) in ACTIVE.lock().await.iter() {
        let Some(slot) = entry.upgrade() else {
            continue;
        };
        if slot.changes.is_empty() {
            continue;
        }
        watching = true;
        if directory.starts_with(root) {
            matched = true;
            slot.changes.refresh();
        }
    }
    matched || !watching
}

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
enum Access {
    Read,
    Save,
    GitWrite,
}

impl Operation {
    /// Only reads may overlap a hook or be abandoned when a viewer leaves.
    /// A Git write must keep its process alive until its hook has finished.
    fn access(self) -> Access {
        match self {
            Self::Watch
            | Self::CancelJump
            | Self::Jump
            | Self::Status
            | Self::List
            | Self::Search
            | Self::Read
            | Self::Diff
            | Self::History
            | Self::Commit => Access::Read,
            Self::Save => Access::Save,
            Self::Stage | Self::Unstage | Self::CommitStaged => Access::GitWrite,
        }
    }

    fn lane(self) -> usize {
        match self {
            Self::Jump => 1,
            Self::CommitStaged => 2,
            _ => 0,
        }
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
            let mut lookup: Option<(u64, CancellationToken)> = None;
            loop {
                tokio::select! {
                    biased;
                    Some(lane) = jobs.next(), if !jobs.is_empty() => {
                        active[lane] = false;
                        if lane == Operation::Jump.lane() {
                            lookup = None;
                        }
                    }
                    next = inbox.recv() => {
                        let Some(request) = next.and_then(Request::parse) else { break };
                        if request.op == Operation::Watch {
                            view.slot.changes.update(&view.answers, &request.frame);
                            continue;
                        }
                        if request.op == Operation::CancelJump {
                            if let Some((id, stop)) = &lookup && *id == request.id {
                                stop.cancel();
                            }
                            continue;
                        }
                        let lane = request.op.lane();
                        if active[lane] {
                            break;
                        }
                        active[lane] = true;
                        if let Some(stop) = &request.cancel {
                            lookup = Some((request.id, stop.clone()));
                        }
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
        // Cancel queued work and reads. Once a Git hook or save has
        // started, finish it on the original checkout even after disconnect.
        view.slot.changes.remove(&view.answers);
        view.leaving.cancel();
        if let Ok(mut server) = view.slot.navigation.try_lock() {
            server.take_if(|worker| worker.viewer.ptr_eq(&Arc::downgrade(&view.id)));
        }
        while jobs.next().await.is_some() {}
        drop(jobs);
        drop(view);
        prune(&mut *ACTIVE.lock().await);
    }
}

struct Request {
    frame: Vec<u8>,
    id: u64,
    op: Operation,
    retry: bool,
    cancel: Option<CancellationToken>,
}

impl Request {
    fn parse(frame: Vec<u8>) -> Option<Self> {
        #[derive(Deserialize)]
        struct Header {
            id: Option<u64>,
            op: Operation,
            #[serde(default)]
            retry: bool,
        }
        if !(1..=MAX_FRAME).contains(&frame.len()) {
            return None;
        }
        let Header { id, op, retry } = serde_json::from_slice(&frame).ok()?;
        Some(Self {
            id: if op == Operation::Watch { 0 } else { id? },
            op,
            retry,
            cancel: (op == Operation::Jump).then(CancellationToken::new),
            frame,
        })
    }

    fn error(&self, code: &'static str) -> Vec<u8> {
        format!(r#"{{"id":{},"error":"{code}"}}"#, self.id).into_bytes()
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
        let jump = request.cancel.is_some();
        let commit = request.op == Operation::CommitStaged;
        let next = async {
            let room = self.answers.reserve().await.ok()?;
            let mut held = if let Some(stop) = &request.cancel {
                tokio::select! {
                    biased;
                    () = stop.cancelled() => {
                        room.send(request.error("cancelled"));
                        return None;
                    }
                    held = self.slot.navigation.lock() => held,
                }
            } else {
                self.slot.worker.lock().await
            };
            // A server can cache an unsaved overlay. Only its original viewer
            // may reuse it, even when two people share the same checkout.
            if jump {
                held.take_if(|worker| request.retry || !worker.viewer.ptr_eq(&viewer));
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
                    Err(_) if request.op.access() == Access::Read => committing = true,
                    Err(_) => {
                        room.send(request.error("committing"));
                        return None;
                    }
                }
            }
            let path = if held.is_none() {
                crate::agents::tool_path(jump && request.retry).await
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
        let outcome = async {
            let mut worker = match held.take() {
                Some(worker) => worker,
                None => Worker::start(&self.path, path, viewer)?,
            };
            let answer = tokio::select! {
                biased;
                () = self.leaving.cancelled(), if request.op.access() == Access::Read => {
                    worker.abandon();
                    return Ok(None);
                }
                result = worker.exchange(&self.answers, &request, committing) => result?,
            };
            if !commit {
                *held = Some(worker);
            } else if let Ok(mut home) = self.slot.worker.try_lock()
                && home.is_none()
            {
                *home = Some(worker);
            }
            Ok::<_, io::Error>(Some(answer))
        }
        .await;
        match outcome {
            Ok(Some(reply)) if !self.leaving.is_cancelled() => room.send(reply),
            // A write can finish after the session has moved elsewhere.
            Ok(_) => (),
            Err(_) if jump || committing => room.send(request.error("busy")),
            Err(error) => {
                tracing::warn!(%error, "code worker stopped");
                self.slot.stopped.cancel();
            }
        }
        if commit {
            drop(held);
            self.slot.changes.refresh();
        }
    }
}

/// The table names only checkouts that someone views and whose worker runs.
fn prune(active: &mut HashMap<PathBuf, Weak<Slot>>) {
    active.retain(|_, entry| entry.upgrade().is_some_and(|s| !s.stopped.is_cancelled()));
}

pub(crate) async fn open(folder: watch::Receiver<PathBuf>) -> Result<PipeEnds, Text> {
    let checkout = Checkout::new(folder)
        .await
        .ok_or_else(|| text!("The session of this canvas closed."))?;
    let slot = {
        let mut active = ACTIVE.lock().await;
        prune(&mut active);
        if let Some(slot) = active.get(&checkout.path).and_then(Weak::upgrade) {
            slot
        } else {
            if active.len() >= MOST_ROOTS {
                return Err(text!("The canvas is busy. Try again in a moment."));
            }
            let slot = Arc::new(Slot::default());
            slot.changes.start(checkout.path.clone());
            active.insert(checkout.path.clone(), Arc::downgrade(&slot));
            slot
        }
    };
    // A watch update or notification can accompany the three requests.
    let (sender, inbox) = mpsc::channel(LANES + 1);
    let (answers, receiver) = mpsc::channel(LANES + 1);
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
    async fn a_viewer_can_cancel_its_queued_jump_without_taking_over_another_viewers_server() {
        let root = tempfile::tempdir().unwrap();
        let (_folder, path) = watch::channel(root.path().to_owned());
        let slot = Arc::new(Slot::default());
        let _other = slot.navigation.lock().await;
        let (sender, inbox) = mpsc::channel(LANES);
        let (answers, mut replies) = mpsc::channel(LANES);
        let checkout = Checkout::new(path).await.unwrap();
        let task = tokio::spawn(checkout.run(slot.clone(), inbox, answers));
        for id in [42, 43] {
            for op in ["jump", "cancelJump"] {
                let request = serde_json::json!({"op":op,"id":id});
                sender.send(request.to_string().into_bytes()).await.unwrap();
            }
            let reply: serde_json::Value =
                serde_json::from_slice(&replies.recv().await.unwrap()).unwrap();
            assert_eq!(reply, serde_json::json!({"id":id,"error":"cancelled"}));
        }
        drop(sender);
        task.await.unwrap();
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
