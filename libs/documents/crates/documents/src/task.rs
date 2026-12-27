//! A document while it is open: its edits, its viewers, and when it is saved and closed.

use std::{collections::HashMap, io, path::PathBuf, sync::Arc, time::Duration};

use document::{ClosedReason, Effect, Hash, Input, Live, PipeId, Rev, Viewer};
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};

mod open;
mod outgoing;
mod saving;

pub(crate) use open::start;
pub(crate) use outgoing::Outgoing;

use crate::{
    disk::Stamp,
    journal::Journal,
    memory::{Memory, Remembered},
    watch::{State, Watch},
};

const SAVE_AFTER_LAST: Duration = Duration::from_secs(2);
const SAVE_AFTER_FIRST: Duration = Duration::from_secs(15);
const CLOSE_AFTER: Duration = Duration::from_mins(1);
const RETRY_SAVE: Duration = Duration::from_secs(1);
const COMMANDS: usize = 256;
const BATCH: usize = 64;
const OUTSIDE: &str = "Another program";

pub(crate) enum Command {
    Connect {
        pipe: PipeId,
        viewer: Viewer,
        outgoing: Outgoing,
        accepted: oneshot::Sender<()>,
    },
    Input(Input),
    Close(ClosedReason),
}

fn new_epoch() -> io::Result<u64> {
    Ok(getrandom::u64()? >> 16)
}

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
    /// When the first and the last edit came that the file does not have.
    unsaved: Option<(Instant, Instant)>,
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
                            // Acknowledge an edit only with its log.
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
                    accepted,
                } => {
                    self.close_at = None;
                    self.pipes.insert(pipe, outgoing);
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
                    let next = self.document.step(input);
                    let at_once = next.iter().any(|effect| {
                        matches!(
                            effect,
                            Effect::Send { catchup: true, .. } | Effect::Settle { .. }
                        )
                    });
                    effects.extend(next);
                    if at_once {
                        self.run_effects(std::mem::take(&mut effects))?;
                    }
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
            .unsaved
            .map(|(first, last)| (first + SAVE_AFTER_FIRST).min(last + SAVE_AFTER_LAST));
        [saving, self.retry_at, self.close_at]
            .into_iter()
            .flatten()
            .min()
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
                    let first = self.unsaved.map_or(now, |(first, _)| first);
                    self.unsaved = Some((first, now));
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
                Effect::Settle { mine } => self.settle(mine)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn send_all(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            if let Effect::Send { to, frame, catchup } = effect {
                self.send(&to, &frame, catchup);
            }
        }
    }

    fn send(&mut self, to: &[PipeId], frame: &Arc<[u8]>, catchup: bool) {
        let behind = to
            .iter()
            .copied()
            .filter(|id| {
                self.pipes
                    .get(id)
                    .is_some_and(|outgoing| !outgoing.send(frame, catchup))
            })
            .collect::<Vec<_>>();
        for pipe in behind {
            self.pipes.remove(&pipe);
            let more = self.document.step(Input::Left { pipe });
            self.send_all(more);
        }
    }

    fn close_pipes(&mut self, reason: ClosedReason) {
        let effects = self.document.step(Input::Closing { reason });
        self.send_all(effects);
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
