use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use document::{ClosedReason, Effect, Hash, Input, PipeId, Viewer};
use sha2::{Digest as _, Sha256};
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};

use crate::{
    OpenError,
    disk::{self, Stamp},
    journal::{self, Found, Journal},
    live::{Live, Opener},
    memory::{self, Memory, Remembered},
    watch::{State, Watch},
};

const SAVE_AFTER_LAST: Duration = Duration::from_secs(2);
const SAVE_AFTER_FIRST: Duration = Duration::from_secs(15);
const CLOSE_AFTER: Duration = Duration::from_mins(1);
const RETRY_SAVE: Duration = Duration::from_secs(1);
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

fn hash_of(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

/// The epoch keeps 48 bits so JavaScript views hold it without losing precision.
fn new_epoch() -> io::Result<u64> {
    Ok(getrandom::u64()? >> 16)
}

pub(crate) fn start(
    path: PathBuf,
    folder: PathBuf,
    format: Arc<dyn Opener>,
    memory: Arc<Memory>,
) -> Result<mpsc::Sender<Command>, OpenError> {
    let (file, stamp) = disk::read_file(&path).map_err(|error| match error.kind() {
        io::ErrorKind::FileTooLarge => OpenError::TooLarge,
        _ => OpenError::Io(error),
    })?;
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
    let found = Journal::find(folder, path);
    if let Ok(Some(found)) = found {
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
    let remembered = memory.recall(path);
    let seqs = memory::seqs_of(&remembered);
    if let Err(error) = found
        && (error.kind() != io::ErrorKind::NotFound
            || !journal::already_saved(folder, hash_of(disk), &seqs).unwrap_or(false))
    {
        return Err(OpenError::Recovery(error));
    }
    let epoch = new_epoch()?;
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
        let mut watch = Watch::start(&self.path).await;
        if self.look_at_file(&mut watch).await {
            return;
        }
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
                () = watch.changed() => {
                    if self.look_at_file(&mut watch).await {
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
                    viewer,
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
                    effects.extend(self.document.step(Input::Connected {
                        pipe,
                        viewer,
                        recovery: self.journal.is_none(),
                    }));
                }
                Command::Input(input) => {
                    if let Input::Left { pipe } = &input {
                        self.pipes.remove(pipe);
                    }
                    effects.extend(self.document.step(input));
                }
                Command::Close { reason, done } => {
                    self.run_effects(effects);
                    self.finish(reason).await;
                    let _sent = done.send(());
                    return true;
                }
            }
        }
        self.run_effects(effects);
        self.rotate_if_needed().await;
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

    fn run_effects(&mut self, effects: Vec<Effect>) {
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
                _ => {}
            }
        }
    }

    async fn rotate_if_needed(&mut self) {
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
        if self.document.rev() != self.document.saved_rev() {
            let result = self.save_changes().await;
            self.first_unsaved = None;
            self.last_unsaved = None;
            if let Err(problem) = result {
                tracing::debug!(%problem, "the save waits");
                let effects = self.document.step(Input::SaveWaits);
                self.send_all(effects);
            }
            if self.document.rev() != self.document.saved_rev() {
                self.retry_at = Some(Instant::now() + RETRY_SAVE);
                return;
            }
        }
        // Rotate only after the matching bytes are durable, including when
        // a timer or a restored journal retries the save.
        if self.should_rotate() {
            self.start_new_journal();
        }
    }

    async fn save_changes(&mut self) -> io::Result<()> {
        // A final save can precede the next watch event. Reconcile first,
        // including replacements that preserved the timestamp and file size.
        let expected = self.refresh().await?;
        let effects = self.document.step(Input::Save {
            file: self.disk.clone(),
        });
        for effect in effects {
            match effect {
                Effect::Write { rev, file } => {
                    let Some(journal) = &mut self.journal else {
                        return Err(io::Error::other("the journal is unavailable"));
                    };
                    let (saved, stamp) = disk::replace(&self.path, file, expected).await?;
                    if let Err(problem) = journal.saved(rev, &hash_of(&saved)) {
                        tracing::warn!(%problem, "the journal missed a save");
                    }
                    self.disk = saved;
                    self.stamp = Some(stamp);
                    let effects = self.document.step(Input::Saved { rev });
                    self.send_all(effects);
                }
                Effect::Send { to, frame, catchup } => self.send(&to, &frame, catchup),
                _ => {}
            }
        }
        Ok(())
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

    async fn look_at_file(&mut self, watch: &mut Watch) -> bool {
        match watch.inspect(&self.path).await {
            State::Removed => {
                self.remove_gone();
                return true;
            }
            State::Present(stamp) if self.journal.is_some() && Some(stamp) != self.stamp => {
                if let Err(problem) = self.refresh().await {
                    tracing::debug!(%problem, "waiting for the outside edit");
                }
            }
            _ => {}
        }
        self.rotate_if_needed().await;
        false
    }

    async fn refresh(&mut self) -> io::Result<Stamp> {
        let (file, stamp) = disk::read(&self.path).await?;
        if file != self.disk {
            let effects = self.document.step(Input::FileChanged {
                file: file.clone(),
                writer: OUTSIDE.to_owned(),
            });
            if !effects.contains(&Effect::FileTaken) {
                return Err(io::Error::other("the outside edit is unreadable"));
            }
            self.disk = file;
            self.run_effects(effects);
        }
        self.stamp = Some(stamp);
        Ok(stamp)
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
