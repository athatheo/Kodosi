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

use document::{ClosedReason, Effect, Hash, Input, PipeId, Rev, Viewer};
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};

use crate::{
    OpenError, Worker,
    disk::{self, Stamp, hash_of},
    journal::{Found, Journal},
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
        accepted: oneshot::Sender<()>,
    },
    Input(Input),
    Close(ClosedReason),
}

struct Outgoing {
    frames: mpsc::UnboundedSender<Arc<[u8]>>,
    waiting: Arc<AtomicUsize>,
}

fn new_epoch() -> io::Result<u64> {
    Ok(getrandom::u64()? >> 16)
}

pub(crate) fn start(
    path: PathBuf,
    folder: PathBuf,
    format: Arc<dyn Opener>,
    memory: Arc<Memory>,
) -> Result<Worker, OpenError> {
    let (file, stamp) = disk::read_file(&path).map_err(|error| match error.kind() {
        io::ErrorKind::FileTooLarge => OpenError::TooLarge,
        _ => OpenError::Io(error),
    })?;
    let (document, journal, mismatched, remembered) =
        match open_or_restore(&path, &folder, &file, format.as_ref(), &memory) {
            Ok(opened) => opened,
            Err(error @ OpenError::Recovery(_)) => {
                tracing::warn!(%error, "showing the saved file read-only");
                let document = format
                    .open(file.clone(), new_epoch()?, HashMap::new())
                    .map_err(|_| error)?;
                (document, Log::Recovery, None, HashMap::new())
            }
            Err(error) => return Err(error),
        };
    let disk = match mismatched {
        Some(expected) => Disk::Expected(expected),
        None => Disk::Current(file, stamp),
    };
    let unsaved = (document.rev() != document.saved_rev()).then(Instant::now);
    let (commands, incoming) = mpsc::channel(COMMANDS);
    let task = Task {
        document,
        journal,
        path,
        folder,
        disk,
        refused: None,
        pipes: HashMap::new(),
        first_unsaved: unsaved,
        last_unsaved: unsaved,
        retry_at: None,
        close_at: Some(Instant::now() + CLOSE_AFTER),
        memory,
        remembered,
    };
    let finished = tokio::spawn(task.run(incoming));
    Ok(Worker { commands, finished })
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
        let mismatched = (hash_of(disk) != known).then_some(known);
        let document = format
            .restore(original, restored, &records)
            .map_err(|problem| {
                OpenError::Recovery(io::Error::new(io::ErrorKind::InvalidData, problem))
            })?;
        let journal = Journal::resume(folder, whole).map_err(OpenError::Recovery)?;
        memory.forget(path)?;
        return Ok((document, Log::Active(journal), mismatched, HashMap::new()));
    }
    let remembered = memory.recall(path);
    let seqs = memory::seqs_of(&remembered);
    if let Err(error) = found {
        return Err(OpenError::Recovery(error));
    }
    let epoch = new_epoch()?;
    let document = format.open(disk.to_vec(), epoch, seqs)?;
    Ok((document, Log::Fresh(epoch), None, remembered))
}

type Opened = (
    Box<dyn Live>,
    Log,
    Option<Hash>,
    HashMap<String, Remembered>,
);

enum Log {
    Fresh(u64),
    Active(Journal),
    Recovery,
}

enum Disk {
    Current(Vec<u8>, Stamp),
    Expected(Hash),
}

impl Disk {
    fn stamp(&self) -> Option<Stamp> {
        match self {
            Self::Current(_, stamp) => Some(*stamp),
            Self::Expected(_) => None,
        }
    }

    fn file(&self) -> io::Result<&[u8]> {
        match self {
            Self::Current(file, _) => Ok(file),
            Self::Expected(_) => Err(io::Error::other(
                "the outside write has not been reconciled",
            )),
        }
    }
}

enum Work {
    Batch(Vec<Command>),
    Deadline,
    Outside,
    Removed,
    Close,
}

struct Task {
    document: Box<dyn Live>,
    journal: Log,
    path: PathBuf,
    folder: PathBuf,
    disk: Disk,
    refused: Option<(Stamp, Rev, Hash)>,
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
        let mut work = self.inspect(&mut watch).await;
        loop {
            if let Some(current) = work {
                let processed = tokio::task::spawn_blocking(move || {
                    match self.process(current) {
                        Ok(false) => Some(self),
                        Ok(true) => None,
                        Err(problem) => {
                            // An edit must never be acknowledged without its log.
                            tracing::warn!(%problem, "the document journal failed");
                            self.close_pipes(ClosedReason::Failed);
                            None
                        }
                    }
                })
                .await;
                match processed {
                    Ok(Some(task)) => self = task,
                    Ok(None) => return,
                    Err(problem) => {
                        tracing::warn!(%problem, "the document worker stopped");
                        return;
                    }
                }
            }
            let deadline = self.next_deadline();
            work = tokio::select! {
                first = commands.recv() => Some(match first {
                    Some(command) => {
                        let mut batch = vec![command];
                        while batch.len() < BATCH {
                            let Ok(command) = commands.try_recv() else { break };
                            batch.push(command);
                        }
                        Work::Batch(batch)
                    }
                    None => Work::Close,
                }),
                () = sleep_until(deadline) => Some(Work::Deadline),
                () = watch.changed() => self.inspect(&mut watch).await,
            };
        }
    }

    async fn inspect(&mut self, watch: &mut Watch) -> Option<Work> {
        match watch.inspect(&self.path).await {
            State::Removed => Some(Work::Removed),
            State::Present(stamp)
                if !matches!(self.journal, Log::Recovery) && Some(stamp) != self.disk.stamp() =>
            {
                Some(Work::Outside)
            }
            _ => None,
        }
    }

    fn process(&mut self, work: Work) -> io::Result<bool> {
        match work {
            Work::Batch(batch) => return self.take(batch),
            Work::Deadline => {
                if self.close_at.is_some_and(|at| at <= Instant::now()) {
                    self.finish(ClosedReason::Failed)?;
                    return Ok(true);
                }
                self.retry_at = None;
                self.save()?;
            }
            Work::Outside => {
                if self.refresh()?.is_some() {
                    self.rotate_if_needed()?;
                }
            }
            Work::Removed => {
                self.close_pipes(ClosedReason::Removed);
                self.remove_clean_journal();
                return Ok(true);
            }
            Work::Close => {
                self.finish(ClosedReason::Failed)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn take(&mut self, batch: Vec<Command>) -> io::Result<bool> {
        let mut effects = Vec::new();
        for command in batch {
            match command {
                Command::Connect {
                    pipe,
                    viewer,
                    outgoing,
                    waiting,
                    accepted,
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
                        recovery: matches!(self.journal, Log::Recovery),
                    }));
                    let _joined = accepted.send(());
                }
                Command::Input(input) => {
                    if let Input::Left { pipe } = &input {
                        self.pipes.remove(pipe);
                    }
                    effects.extend(self.document.step(input));
                }
                Command::Close(reason) => {
                    self.run_effects(effects)?;
                    self.finish(reason)?;
                    return Ok(true);
                }
            }
        }
        self.run_effects(effects)?;
        self.rotate_if_needed()?;
        if self.document.is_empty() && self.close_at.is_none() {
            let wait = if !matches!(self.journal, Log::Recovery) {
                CLOSE_AFTER
            } else {
                Duration::ZERO
            };
            self.close_at = Some(Instant::now() + wait);
        }
        Ok(false)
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

    fn writable_log(&mut self) -> io::Result<&mut Journal> {
        if let Log::Fresh(epoch) = self.journal {
            let journal = Journal::start(
                &self.folder,
                &self.path,
                self.disk.file()?,
                epoch,
                0,
                memory::seqs_of(&self.remembered),
                Default::default(),
            )?;
            self.journal = Log::Active(journal);
            self.memory.forget(&self.path)?;
        }
        match &mut self.journal {
            Log::Active(journal) => Ok(journal),
            _ => Err(io::Error::other("the journal is unavailable")),
        }
    }

    fn run_effects(&mut self, effects: Vec<Effect>) -> io::Result<()> {
        let mut appended = false;
        let mut sends = Vec::new();
        for effect in effects {
            match effect {
                Effect::Append(record) => {
                    self.writable_log()?.append(&record)?;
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
        if appended {
            self.writable_log()?.sync()?;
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
        Ok(())
    }

    fn rotate_if_needed(&mut self) -> io::Result<()> {
        if self.retry_at.is_none() && self.should_rotate() {
            self.save()?;
        }
        Ok(())
    }

    fn should_rotate(&self) -> bool {
        self.disk.stamp().is_some()
            && matches!(&self.journal, Log::Active(journal)
                if self.document.needs_seal() || journal.bytes() > MOST_JOURNAL)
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

    fn save(&mut self) -> io::Result<()> {
        if self.document.rev() != self.document.saved_rev() {
            let expected = match self.disk.stamp().filter(|stamp| stamp.current(&self.path)) {
                Some(stamp) => Some(stamp),
                None => self.refresh()?,
            };
            self.first_unsaved = None;
            self.last_unsaved = None;
            if let Some(expected) = expected {
                self.save_changes(expected)?;
            }
            if self.document.rev() != self.document.saved_rev() {
                let effects = self.document.step(Input::SaveWaits);
                self.send_all(effects);
                self.retry_at = Some(Instant::now() + RETRY_SAVE);
                return Ok(());
            }
        }
        if self.should_rotate() {
            self.start_new_journal()?;
        }
        Ok(())
    }

    fn save_changes(&mut self, expected: Stamp) -> io::Result<()> {
        for effect in self.document.save(self.disk.file()?) {
            match effect {
                Effect::Write { rev, file } => {
                    let (saved, stamp) = match disk::replace(&self.path, file, expected) {
                        Ok(saved) => saved,
                        Err(problem) => {
                            tracing::debug!(%problem, "the save waits");
                            return Ok(());
                        }
                    };
                    self.writable_log()?.saved(rev, &hash_of(&saved))?;
                    self.disk = Disk::Current(saved, stamp);
                    let effects = self.document.step(Input::Saved { rev });
                    self.send_all(effects);
                }
                Effect::Send { to, frame, catchup } => self.send(&to, &frame, catchup),
                _ => {}
            }
        }
        Ok(())
    }

    fn start_new_journal(&mut self) -> io::Result<()> {
        let epoch = new_epoch()?;
        let seqs = self.document.seqs();
        self.memory.keep(
            &self.path,
            memory::remembered(&self.remembered, seqs.clone()),
        )?;
        self.journal = Log::Fresh(epoch);
        self.journal = Log::Active(Journal::start(
            &self.folder,
            &self.path,
            self.disk.file()?,
            epoch,
            self.document.rev(),
            seqs,
            self.document.file_ids(),
        )?);
        self.memory.forget(&self.path)?;
        let file = self.disk.file()?.to_vec();
        let effects = self.document.step(Input::Rebased { file, epoch });
        self.send_all(effects);
        Ok(())
    }

    fn refresh(&mut self) -> io::Result<Option<Stamp>> {
        let refused = self
            .refused
            .filter(|(_, rev, _)| *rev == self.document.rev());
        if refused.is_some_and(|(stamp, ..)| stamp.current(&self.path)) {
            return Ok(None);
        }
        let (file, stamp) = match disk::read_file(&self.path) {
            Ok(found) => found,
            Err(problem) => {
                tracing::debug!(%problem, "waiting for the outside edit");
                return Ok(None);
            }
        };
        let changed = match &self.disk {
            Disk::Current(known, _) if *known == file => None,
            Disk::Current(..) => Some(hash_of(&file)),
            Disk::Expected(expected) => Some(hash_of(&file)).filter(|hash| hash != expected),
        };
        if let Some(digest) = changed {
            if refused.is_some_and(|(_, _, prior)| prior == digest) {
                self.refused = Some((stamp, self.document.rev(), digest));
                return Ok(None);
            }
            let effects = self.document.step(Input::FileChanged {
                file: file.clone(),
                writer: OUTSIDE.to_owned(),
            });
            if !effects.contains(&Effect::FileTaken) {
                self.refused = Some((stamp, self.document.rev(), digest));
                return Ok(None);
            }
            self.run_effects(effects)?;
        }
        self.refused = None;
        self.disk = Disk::Current(file, stamp);
        Ok(Some(stamp))
    }

    fn close_pipes(&mut self, reason: ClosedReason) {
        let effects = self.document.step(Input::Closing { reason });
        self.send_all(effects);
    }

    fn finish(&mut self, reason: ClosedReason) -> io::Result<()> {
        if matches!(self.journal, Log::Active(_))
            && self.document.rev() == self.document.saved_rev()
            && !self
                .disk
                .stamp()
                .is_some_and(|stamp| stamp.current(&self.path))
            && self.refresh()?.is_none()
        {
            self.close_pipes(reason);
            return Ok(());
        }
        self.save()?;
        self.close_pipes(reason);
        self.remove_clean_journal();
        Ok(())
    }

    fn remove_clean_journal(&mut self) {
        if self.document.rev() != self.document.saved_rev() {
            return;
        }
        let Log::Active(journal) = std::mem::replace(&mut self.journal, Log::Recovery) else {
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
