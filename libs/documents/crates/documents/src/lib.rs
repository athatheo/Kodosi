mod disk;
mod journal;
mod live;
mod memory;
mod task;
mod watch;

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

pub use document::Viewer;
use document::{ClosedReason, Input, PipeId};
pub use live::{Formats, Live, Opener, format};
use memory::Memory;
use sha2::{Digest as _, Sha256};
use task::Command;
use tokio::sync::mpsc;

const MOST_OPEN: usize = 8;
const MOST_FILE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("{0} documents are open on this computer. Close one first.")]
    TooMany(usize),
    #[error("This file is larger than {} MB.", MOST_FILE_BYTES / 1024 / 1024)]
    TooLarge,
    #[error("This kind of file cannot open here.")]
    UnknownKind,
    #[error(transparent)]
    Unreadable(#[from] document::Unreadable),
    #[error("The document's edit history could not be restored: {0}")]
    Recovery(#[source] io::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The document closed.")]
pub struct Closed;

struct Worker {
    commands: mpsc::Sender<Command>,
    finished: tokio::task::JoinHandle<()>,
}

type Slot = Arc<tokio::sync::Mutex<Option<Worker>>>;

struct Shared {
    state: PathBuf,
    formats: Formats,
    memory: Arc<Memory>,
    open: Mutex<HashMap<PathBuf, Slot>>,
    // Joining an existing document need not wait on a different file's parser.
    // Shutdown waits for all joins, including paths still being resolved.
    lifecycle: Arc<tokio::sync::RwLock<()>>,
    next_pipe: AtomicU64,
}

#[derive(Clone)]
pub struct Documents {
    shared: Arc<Shared>,
}

impl Documents {
    pub fn new(state_folder: impl Into<PathBuf>, formats: Formats) -> Self {
        let state: PathBuf = state_folder.into();
        let memory = Arc::new(Memory::new(state.clone()));
        journal::sweep(&state, &memory);
        Self {
            shared: Arc::new(Shared {
                memory,
                state,
                formats,
                open: Mutex::default(),
                lifecycle: Arc::default(),
                next_pipe: AtomicU64::new(1),
            }),
        }
    }

    pub async fn open(&self, path: &Path, viewer: Viewer) -> Result<Pipe, OpenError> {
        let joining = Arc::clone(&self.shared.lifecycle).read_owned().await;
        let path = real_path(path).await?;
        let format = self
            .shared
            .formats
            .of(&path)
            .ok_or(OpenError::UnknownKind)?;
        let mut slot = self.slot(&path)?.lock_owned().await;
        let id = self.shared.next_pipe.fetch_add(1, Ordering::Relaxed);
        if let Some(worker) = slot.as_mut() {
            if let Some(pipe) = worker.connect(id, viewer.clone()).await {
                return Ok(pipe);
            }
            // An idle timeout or removal won the race with Connect. Wait
            // for the old writer to release this path before opening it again.
            worker.join().await;
            *slot = None;
        }

        let folder = self.shared.state.join(name_of(&path));
        let memory = Arc::clone(&self.shared.memory);
        // A cancelled opener must leave the writer visible to shutdown.
        let (_joining, slot) = tokio::task::spawn_blocking(move || {
            *slot = Some(task::start(path, folder, format, memory)?);
            Ok::<_, OpenError>((joining, slot))
        })
        .await
        .map_err(io::Error::other)??;
        let closed = || io::Error::other("the document closed");
        let worker = slot.as_ref().ok_or_else(closed)?;
        Ok(worker.connect(id, viewer).await.ok_or_else(closed)?)
    }

    fn slot(&self, path: &Path) -> Result<Slot, OpenError> {
        let mut open = self.lock();
        if let Some(slot) = open.get(path) {
            return Ok(Arc::clone(slot));
        }
        // Count pending parsers toward the same open-document limit. A
        // caller on its way to lock a slot already holds a strong reference.
        open.retain(|_, slot| {
            Arc::get_mut(slot).is_none_or(|slot| {
                slot.get_mut()
                    .as_ref()
                    .is_some_and(|worker| !worker.finished.is_finished())
            })
        });
        if open.len() >= MOST_OPEN {
            return Err(OpenError::TooMany(MOST_OPEN));
        }
        let slot = Slot::default();
        open.insert(path.to_owned(), Arc::clone(&slot));
        Ok(slot)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Slot>> {
        self.shared
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn close(&self) {
        let _closing = self.shared.lifecycle.write().await;
        let open = self.lock().values().cloned().collect::<Vec<_>>();
        for slot in open {
            finish(slot, ClosedReason::Failed).await;
        }
        self.lock().clear();
    }

    pub async fn close_for_removal(&self, path: &Path) {
        let _closing = self.shared.lifecycle.read().await;
        let Ok(path) = real_path(path).await else {
            return;
        };
        let existing = self.lock().get(&path).cloned();
        if let Some(slot) = existing {
            finish(slot, ClosedReason::Removed).await;
        }
    }
}

async fn finish(slot: Slot, reason: ClosedReason) {
    let mut entry = slot.lock().await;
    if let Some(worker) = entry.as_mut() {
        let _sent = worker.commands.send(Command::Close(reason)).await;
        worker.join().await;
        *entry = None;
    }
}

impl Worker {
    async fn join(&mut self) {
        if let Err(error) = (&mut self.finished).await {
            tracing::warn!(%error, "the document worker stopped");
        }
    }

    async fn connect(&self, id: PipeId, viewer: Viewer) -> Option<Pipe> {
        let (outgoing, incoming) = mpsc::unbounded_channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let (accepted, connected) = tokio::sync::oneshot::channel();
        self.commands
            .send(Command::Connect {
                pipe: id,
                viewer,
                outgoing,
                waiting: Arc::clone(&waiting),
                accepted,
            })
            .await
            .ok()?;
        // Build the pipe before waiting so cancellation queues Left too.
        let pipe = Pipe {
            id,
            commands: self.commands.clone(),
            incoming,
            waiting,
        };
        connected.await.ok()?;
        Some(pipe)
    }
}

pub async fn real_path(path: &Path) -> io::Result<PathBuf> {
    let real = tokio::fs::canonicalize(path).await?;
    #[cfg(windows)]
    if let Some(plain) = real
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .filter(|plain| plain.get(1..3) == Some(r":\"))
    {
        return Ok(PathBuf::from(plain));
    }
    Ok(real)
}

fn name_of(path: &Path) -> String {
    document::hex(&Sha256::digest(path.as_os_str().as_encoded_bytes())[..16])
}

pub struct Pipe {
    id: PipeId,
    commands: mpsc::Sender<Command>,
    incoming: mpsc::UnboundedReceiver<Arc<[u8]>>,
    waiting: Arc<AtomicUsize>,
}

impl Pipe {
    pub async fn send(&self, frame: Vec<u8>) -> Result<(), Closed> {
        let input = Input::Message {
            pipe: self.id,
            frame,
        };
        self.commands
            .send(Command::Input(input))
            .await
            .map_err(|_| Closed)
    }

    pub async fn receive(&mut self) -> Option<Arc<[u8]>> {
        let frame = self.incoming.recv().await?;
        self.waiting.fetch_sub(frame.len(), Ordering::Relaxed);
        Some(frame)
    }

    pub fn is_closed(&self) -> bool {
        self.incoming.is_closed()
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let left = Command::Input(Input::Left { pipe: self.id });
        if let Err(mpsc::error::TrySendError::Full(left)) = self.commands.try_send(left) {
            let commands = self.commands.clone();
            tokio::spawn(async move {
                drop(commands.send(left).await);
            });
        }
    }
}
