use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

use document::{ClosedReason, Effect, Hash, Input, PipeId, Rev, Viewer};
use sha2::{Digest as _, Sha256};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, MissedTickBehavior},
};

use crate::{
    OpenError,
    journal::{Found, Journal},
    live::{Live, Opener},
    memory::{self, Memory, Remembered},
};

const SAVE_AFTER_LAST: Duration = Duration::from_secs(2);
const SAVE_AFTER_FIRST: Duration = Duration::from_secs(15);
const CLOSE_AFTER: Duration = Duration::from_mins(1);
const RETRY_SAVE: Duration = Duration::from_secs(1);
const WATCH_EVERY: Duration = Duration::from_secs(1);
const MOST_WAITING: usize = 8 * 1024 * 1024;
const MOST_JOURNAL: u64 = 64 * 1024 * 1024;
const COMMANDS: usize = 256;
const BATCH: usize = 64;
const OUTSIDE: &str = "Another program";

pub(crate) enum Command {
    Connect {
        pipe: PipeId,
        viewer: Viewer,
        outgoing: mpsc::UnboundedSender<Arc<[u8]>>,
        waiting: Arc<AtomicUsize>,
    },
    Input(Input),
    Close {
        reason: ClosedReason,
        done: oneshot::Sender<()>,
    },
}

struct Outgoing {
    frames: mpsc::UnboundedSender<Arc<[u8]>>,
    waiting: Arc<AtomicUsize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    changed: Option<SystemTime>,
}

fn stamp_of(metadata: &std::fs::Metadata) -> Stamp {
    Stamp {
        size: metadata.len(),
        changed: metadata.modified().ok(),
    }
}

fn hash_of(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

/// The epoch keeps 48 bits so JavaScript views hold it without losing precision.
fn new_epoch() -> io::Result<u64> {
    Ok(getrandom::u64()? >> 16)
}

async fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<std::fs::Metadata> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.saving"));
    let result = async {
        let current = tokio::fs::metadata(path).await?;
        tokio::fs::write(&temporary, bytes).await?;
        // `sync_data` fails on Windows for a handle without write access.
        tokio::fs::OpenOptions::new()
            .write(true)
            .open(&temporary)
            .await?
            .sync_data()
            .await?;
        tokio::fs::set_permissions(&temporary, current.permissions()).await?;
        tokio::fs::rename(&temporary, path).await?;
        tokio::fs::metadata(path).await
    }
    .await;
    if result.is_err() {
        drop(tokio::fs::remove_file(&temporary).await);
    }
    result
}

pub(crate) async fn start(
    path: PathBuf,
    folder: PathBuf,
    format: Arc<dyn Opener>,
    memory: Arc<Memory>,
) -> Result<mpsc::Sender<Command>, OpenError> {
    let file = tokio::fs::read(&path).await?;
    let stamp = stamp_of(&tokio::fs::metadata(&path).await?);
    let (document, journal, journaled, remembered) =
        match open_or_restore(&path, &folder, &file, format.as_ref(), &memory) {
            Ok(opened) => opened,
            Err(error @ OpenError::Recovery(_)) => {
                tracing::warn!(%error, "showing the saved file read-only");
                let document = format
                    .open(file.clone(), new_epoch()?, HashMap::new())
                    .map_err(|_| error)?;
                (document, None, None, HashMap::new())
            }
            Err(error) => return Err(error),
        };
    let (disk, stamp) = journaled.map_or((file, Some(stamp)), |original| (original, None));
    let unsaved = (document.rev() != document.saved_rev()).then(Instant::now);
    let (commands, incoming) = mpsc::channel(COMMANDS);
    let task = Task {
        document,
        journal,
        path,
        folder,
        disk,
        stamp,
        pipes: HashMap::new(),
        first_unsaved: unsaved,
        last_unsaved: unsaved,
        retry_at: None,
        close_at: Some(Instant::now() + CLOSE_AFTER),
        memory,
        remembered,
    };
    tokio::spawn(task.run(incoming));
    Ok(commands)
}

fn open_or_restore(
    path: &Path,
    folder: &Path,
    disk: &[u8],
    format: &dyn Opener,
    memory: &Memory,
) -> Result<Opened, OpenError> {
    if let Some(found) = Journal::find(folder, path).map_err(OpenError::Recovery)? {
        let Found {
            original,
            restored,
            records,
            saved_hash,
            whole,
        } = found;
        let known = saved_hash.unwrap_or_else(|| hash_of(&original));
        let journaled = (hash_of(disk) != known).then(|| original.clone());
        // Starting over would discard the only copy of uncommitted edits.
        let document = format
            .restore(original, restored, &records)
            .map_err(|problem| {
                OpenError::Recovery(io::Error::new(io::ErrorKind::InvalidData, problem))
            })?;
        let journal = Journal::resume(folder, whole).map_err(OpenError::Recovery)?;
        memory.forget(path)?;
        return Ok((document, Some(journal), journaled, HashMap::new()));
    }
    let epoch = new_epoch()?;
    let remembered = memory.recall(path);
    let seqs = memory::seqs_of(&remembered);
    let document = format.open(disk.to_vec(), epoch, seqs.clone())?;
    let journal = Journal::start(folder, path, disk, epoch, 0, seqs)?;
    memory.forget(path)?;
    Ok((document, Some(journal), None, remembered))
}

type Opened = (
    Box<dyn Live>,
    Option<Journal>,
    Option<Vec<u8>>,
    HashMap<String, Remembered>,
);

struct Task {
    document: Box<dyn Live>,
    journal: Option<Journal>,
    path: PathBuf,
    folder: PathBuf,
    disk: Vec<u8>,
    stamp: Option<Stamp>,
    pipes: HashMap<PipeId, Outgoing>,
    first_unsaved: Option<Instant>,
    last_unsaved: Option<Instant>,
    retry_at: Option<Instant>,
    close_at: Option<Instant>,
    memory: Arc<Memory>,
    remembered: HashMap<String, Remembered>,
}

impl Task {
    async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        if self.look_at_file().await {
            return;
        }
        if self.document.needs_seal() {
            self.save().await;
        }
        let mut watch = tokio::time::interval_at(Instant::now() + WATCH_EVERY, WATCH_EVERY);
        watch.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let deadline = self.next_deadline();
            tokio::select! {
                command = commands.recv() => {
                    let Some(command) = command else { break };
                    let mut batch = vec![command];
                    while batch.len() < BATCH {
                        match commands.try_recv() {
                            Ok(command) => batch.push(command),
                            Err(_) => break,
                        }
                    }
                    if self.take(batch).await {
                        return;
                    }
                }
                () = sleep_until(deadline) => {
                    if self.deadline_reached().await {
                        return;
                    }
                }
                _ = watch.tick() => {
                    if self.look_at_file().await {
                        return;
                    }
                }
            }
        }
        self.finish(ClosedReason::Failed).await;
    }

    async fn take(&mut self, batch: Vec<Command>) -> bool {
        let mut effects = Vec::new();
        for command in batch {
            match command {
                Command::Connect {
                    pipe,
                    mut viewer,
                    outgoing,
                    waiting,
                } => {
                    self.close_at = None;
                    self.pipes.insert(
                        pipe,
                        Outgoing {
                            frames: outgoing,
                            waiting,
                        },
                    );
                    viewer.can_edit &= self.journal.is_some();
                    effects.extend(self.document.step(Input::Connected { pipe, viewer }));
                }
                Command::Input(input) => {
                    if let Input::Left { pipe } = &input {
                        self.pipes.remove(pipe);
                    }
                    effects.extend(self.document.step(input));
                }
                Command::Close { reason, done } => {
                    self.run_effects(std::mem::take(&mut effects)).await;
                    self.finish(reason).await;
                    let _sent = done.send(());
                    return true;
                }
            }
        }
        self.run_effects(effects).await;
        if self.document.is_empty() && self.close_at.is_none() {
            let wait = if self.journal.is_some() {
                CLOSE_AFTER
            } else {
                Duration::ZERO
            };
            self.close_at = Some(Instant::now() + wait);
        }
        false
    }

    fn next_deadline(&self) -> Option<Instant> {
        let saving = self
            .first_unsaved
            .zip(self.last_unsaved)
            .map(|(first, last)| (first + SAVE_AFTER_FIRST).min(last + SAVE_AFTER_LAST));
        [saving, self.retry_at, self.close_at]
            .into_iter()
            .flatten()
            .min()
    }

    async fn deadline_reached(&mut self) -> bool {
        let now = Instant::now();
        if self.close_at.is_some_and(|at| at <= now) {
            self.finish(ClosedReason::Failed).await;
            return true;
        }
        self.retry_at = None;
        self.save().await;
        false
    }

    async fn run_effects(&mut self, effects: Vec<Effect>) {
        let mut appended = false;
        let mut sends = Vec::new();
        for effect in effects {
            match effect {
                Effect::Append(record) => {
                    let Some(journal) = &mut self.journal else {
                        continue;
                    };
                    if let Err(problem) = journal.append(&record) {
                        tracing::warn!(%problem, "the journal cannot grow");
                    }
                    appended = true;
                }
                Effect::Unsaved => {
                    let now = Instant::now();
                    self.first_unsaved.get_or_insert(now);
                    self.last_unsaved = Some(now);
                }
                other => sends.push(other),
            }
        }
        if appended
            && let Some(journal) = &self.journal
            && let Err(problem) = journal.sync()
        {
            tracing::warn!(%problem, "the journal did not reach the disk");
        }
        for effect in sends {
            match effect {
                Effect::Send { to, frame, catchup } => self.send(&to, &frame, catchup),
                Effect::Drop { pipe } => {
                    self.pipes.remove(&pipe);
                    let more = self.document.step(Input::Left { pipe });
                    self.send_all(more);
                }
                Effect::Write { rev, file } => self.write(rev, file).await,
                _ => {}
            }
        }
        if self.retry_at.is_none() && self.should_rotate() {
            self.save().await;
        }
    }

    fn should_rotate(&self) -> bool {
        self.journal
            .as_ref()
            .is_some_and(|journal| self.document.needs_seal() || journal.bytes() > MOST_JOURNAL)
    }

    fn send_all(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            if let Effect::Send { to, frame, catchup } = effect {
                self.send(&to, &frame, catchup);
            }
        }
    }

    fn send(&mut self, to: &[PipeId], frame: &Arc<[u8]>, catchup: bool) {
        let mut behind = Vec::new();
        for pipe in to {
            let Some(outgoing) = self.pipes.get(pipe) else {
                continue;
            };
            // Dropping a Pipe queues Left behind its accepted edits. A closed
            // reply channel must not remove the writer before that command.
            if outgoing.frames.is_closed() {
                continue;
            }
            let waiting = outgoing.waiting.load(Ordering::Relaxed);
            if !catchup && waiting > MOST_WAITING {
                behind.push(*pipe);
                continue;
            }
            outgoing.waiting.fetch_add(frame.len(), Ordering::Relaxed);
            if outgoing.frames.send(Arc::clone(frame)).is_err() {
                outgoing.waiting.fetch_sub(frame.len(), Ordering::Relaxed);
            }
        }
        for pipe in behind {
            self.pipes.remove(&pipe);
            let more = self.document.step(Input::Left { pipe });
            self.send_all(more);
        }
    }

    async fn save(&mut self) {
        let file = self.disk.clone();
        let effects = self.document.step(Input::Save { file });
        self.first_unsaved = None;
        self.last_unsaved = None;
        for effect in effects {
            match effect {
                Effect::Write { rev, file } => self.write(rev, file).await,
                Effect::Send { to, frame, catchup } => {
                    self.retry_at = Some(Instant::now() + RETRY_SAVE);
                    self.send(&to, &frame, catchup);
                }
                _ => {}
            }
        }
        // The first write can fail. Rotate only after the matching bytes are
        // durable, including when a timer or a restored journal retries the save.
        if self.document.rev() == self.document.saved_rev() && self.should_rotate() {
            self.start_new_journal();
        }
    }

    async fn write(&mut self, rev: Rev, file: Vec<u8>) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        match write_whole(&self.path, &file).await {
            Ok(metadata) => {
                self.stamp = Some(stamp_of(&metadata));
                if let Err(problem) = journal.saved(rev, &hash_of(&file)) {
                    tracing::warn!(%problem, "the journal missed a save");
                }
                self.disk = file;
                let effects = self.document.step(Input::Saved { rev });
                self.send_all(effects);
            }
            Err(problem) => {
                tracing::debug!(%problem, "the save waits");
                self.retry_at = Some(Instant::now() + RETRY_SAVE);
                let effects = self.document.step(Input::SaveWaits);
                self.send_all(effects);
            }
        }
    }

    fn start_new_journal(&mut self) {
        let Ok(epoch) = new_epoch() else {
            return;
        };
        let started = Journal::start(
            &self.folder,
            &self.path,
            &self.disk,
            epoch,
            self.document.rev(),
            self.document.seqs(),
        );
        match started {
            Ok(journal) => {
                self.journal = Some(journal);
                let file = self.disk.clone();
                let effects = self.document.step(Input::Rebased { file, epoch });
                self.send_all(effects);
            }
            Err(problem) => {
                self.retry_at = Some(Instant::now() + RETRY_SAVE);
                tracing::warn!(%problem, "the journal could not restart");
            }
        }
    }

    async fn look_at_file(&mut self) -> bool {
        let metadata = match tokio::fs::metadata(&self.path).await {
            Ok(metadata) => metadata,
            Err(problem) if problem.kind() == io::ErrorKind::NotFound => {
                self.remove_gone();
                return true;
            }
            Err(_) => return false,
        };
        let stamp = Some(stamp_of(&metadata));
        if self.journal.is_none() || stamp == self.stamp {
            return false;
        }
        let Ok(file) = tokio::fs::read(&self.path).await else {
            return false;
        };
        self.stamp = stamp;
        if hash_of(&file) == hash_of(&self.disk) {
            return false;
        }
        let effects = self.document.step(Input::FileChanged {
            file: file.clone(),
            writer: OUTSIDE.to_owned(),
        });
        if effects.contains(&Effect::FileTaken) {
            self.disk = file;
        }
        self.run_effects(effects).await;
        false
    }

    fn remove_gone(&mut self) {
        let effects = self.document.step(Input::Closing {
            reason: ClosedReason::Removed,
        });
        self.send_all(effects);
        if self.document.rev() == self.document.saved_rev() {
            self.remove_clean_journal();
        }
    }

    async fn finish(&mut self, reason: ClosedReason) {
        self.save().await;
        let saved = self.document.rev() == self.document.saved_rev();
        let effects = self.document.step(Input::Closing { reason });
        self.send_all(effects);
        if saved {
            self.remove_clean_journal();
        }
    }

    fn remove_clean_journal(&mut self) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        let clients = memory::remembered(&self.remembered, self.document.seqs());
        match self.memory.keep(&self.path, clients) {
            Ok(()) => journal.remove(),
            Err(problem) => {
                tracing::warn!(%problem, "the journal stays, as only it knows what the document took");
            }
        }
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
