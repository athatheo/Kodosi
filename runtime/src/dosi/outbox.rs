use std::{collections::VecDeque, io, path::PathBuf};

use serde::{Deserialize, Serialize};

use super::{DosiItem, DosiRecord, chat::MAX_WAITING};
use crate::{Error, Result};

const MAX_PENDING: usize = 512;
// A disconnected host can keep producing replies. Bound the additional
// text across the queue without displacing prompts or turn boundaries.
const EXTRA_REPLY_BYTES: usize = 4 * 1024 * 1024;
const MAX_BYTES: usize = 1024 * 1024;

// Spoken turns belong to a live talk. Replaying them after a restart could run an
// interrupted command, and saving them would put a disk flush before the first reply.
fn durable(record: &DosiRecord) -> bool {
    typed_turn(record).is_some() || matches!(record, DosiRecord::Stop { .. })
}

fn typed_turn(record: &DosiRecord) -> Option<&str> {
    match record {
        DosiRecord::Ask {
            item,
            spoken: false,
            ..
        } => Some(&item.turn),
        _ => None,
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Failed {
    pub conversation: String,
    pub item: DosiItem,
    pub notice: DosiItem,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved<Failures = VecDeque<Failed>, Requests = VecDeque<DosiRecord>> {
    failed: Failures,
    attempted: Option<String>,
    requests: Requests,
}

enum Change<'a> {
    Dispatch,
    Withdraw(&'a str),
    Checkpoint,
}

#[derive(Default, PartialEq, Eq)]
enum Head {
    #[default]
    Ready,
    Writing,
    Retry,
    // The outstanding callback still owns the front slot.
    Retired,
}

pub(super) struct Outbox {
    path: PathBuf,
    failed: VecDeque<Failed>,
    pending: VecDeque<DosiRecord>,
    head: Head,
    recovering: bool,
    attempted: Option<String>,
    checkpoint_due: bool,
}

impl Outbox {
    pub(super) fn open(path: PathBuf) -> Self {
        let saved = std::fs::metadata(&path)
            .ok()
            .filter(|info| info.len() <= MAX_BYTES as u64)
            .and_then(|_| kodosi_os::fs::read_private(&path).ok().flatten())
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .unwrap_or_default();
        let pending = saved
            .requests
            .into_iter()
            .filter(durable)
            .take(MAX_PENDING)
            .collect::<VecDeque<_>>();
        Self {
            path,
            failed: saved.failed,
            recovering: !pending.is_empty(),
            pending,
            attempted: saved.attempted,
            checkpoint_due: false,
            head: Head::Ready,
        }
    }

    pub(super) fn failures(&self) -> impl Iterator<Item = &Failed> {
        self.failed.iter()
    }

    // A removed computer can own several queued turns. Commit the withdrawals
    // and their notices together so recovery sees the same state as the chat.
    pub(super) fn fail(&mut self, turns: &[String], failures: Vec<Failed>) {
        let mut save = !failures.is_empty();
        for turn in turns {
            save |= self.forget(turn);
        }
        if save {
            self.failed.extend(failures);
            self.failed.retain_back(MAX_WAITING);
            self.checkpoint();
        }
    }

    pub(super) fn requests(&self) -> impl Iterator<Item = &DosiRecord> {
        self.pending
            .iter()
            .skip(usize::from(self.head == Head::Retired))
            .filter(|record| durable(record))
    }

    pub(super) fn retrying(&self) -> bool {
        self.head == Head::Retry
    }

    pub(super) fn recovering(&self) -> bool {
        self.recovering
    }

    pub(super) fn writing(&self) -> bool {
        matches!(self.head, Head::Writing | Head::Retired)
    }

    fn room(&self, count: usize) -> bool {
        self.pending.len() + count <= MAX_PENDING
    }

    pub(super) fn begin_with(
        &mut self,
        conversation: String,
        request: DosiRecord,
    ) -> Result<Option<DosiRecord>> {
        if !self.room(2) {
            return Err(Error::Busy);
        }
        self.pending.push_back(DosiRecord::Begin { conversation });
        let result = self.push(request);
        if result.is_err() {
            self.pending.pop_back();
        }
        result
    }

    pub(super) fn push(&mut self, mut record: DosiRecord) -> Result<Option<DosiRecord>> {
        if !self.room(1) {
            return Err(Error::Busy);
        }
        let extra = record.extra_reply_bytes();
        if extra > 0 {
            let queued: usize = self.pending.iter().map(DosiRecord::extra_reply_bytes).sum();
            if queued + extra > EXTRA_REPLY_BYTES {
                record.shorten_reply();
            }
        }
        let save = durable(&record);
        self.pending.push_back(record);
        if save && let Err(error) = self.save(Change::Dispatch) {
            self.pending.pop_back();
            return Err(error.into());
        }
        Ok(self.next())
    }

    // Keep one on-disk format. Borrow the queued payloads during serialization,
    // including attachments, and omit a withdrawal before committing it in memory.
    fn save(&mut self, change: Change<'_>) -> io::Result<()> {
        let requests = self
            .requests()
            .filter(|record| !matches!(change, Change::Withdraw(turn) if typed_turn(record) == Some(turn)))
            .collect::<Vec<_>>();
        // Commit a withdrawal through the same synced rename even when it
        // removes the last request. A plain unlink can be lost on power failure.
        if requests.is_empty() && self.failed.is_empty() && !matches!(change, Change::Withdraw(_)) {
            match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                result => result?,
            }
            self.attempted = None;
            self.checkpoint_due = false;
            return Ok(());
        }
        let attempted = match change {
            Change::Dispatch if !self.recovering && !self.writing() => {
                self.pending.front().and_then(typed_turn)
            }
            _ => self.attempted.as_deref().filter(|turn| {
                requests.first().and_then(|record| typed_turn(record)) == Some(*turn)
            }),
        };
        let saved = Saved {
            failed: &self.failed,
            attempted: attempted.map(str::to_owned),
            requests,
        };
        let bytes = serde_json::to_vec(&saved)?;
        if bytes.len() > MAX_BYTES {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        kodosi_os::fs::write_private_queue(&self.path, &bytes)?;
        self.attempted = saved.attempted;
        self.checkpoint_due = false;
        Ok(())
    }

    fn checkpoint(&mut self) {
        if let Err(error) = self.save(Change::Checkpoint) {
            self.checkpoint_due = true;
            tracing::warn!(%error, "Dosi could not update its outgoing messages");
        }
    }

    pub(super) fn next(&mut self) -> Option<DosiRecord> {
        if self.writing() || self.recovering {
            return None;
        }
        // Finishing a Begin or a previous write can expose a typed request.
        // Never send it until recovery knows that delivery may have started.
        let unmarked = self
            .pending
            .front()
            .and_then(typed_turn)
            .is_some_and(|turn| self.attempted.as_deref() != Some(turn));
        if (unmarked || self.checkpoint_due)
            && let Err(error) = self.save(Change::Dispatch)
        {
            tracing::warn!(%error, "Dosi could not mark an outgoing message for delivery");
            self.head = Head::Retry;
            return None;
        }
        let Some(record) = self.pending.front().cloned() else {
            self.head = Head::Ready;
            return None;
        };
        self.head = Head::Writing;
        Some(record)
    }

    pub(super) fn rejected(&mut self, retry: bool) -> Option<DosiRecord> {
        if self.head == Head::Writing {
            if retry {
                self.head = Head::Retry;
                return None;
            }
            // fail() commits the request and its notice in the same replacement.
            if matches!(self.pending.front(), Some(DosiRecord::Ask { .. })) {
                self.head = Head::Ready;
                return self.pending.front().cloned();
            }
        }
        self.complete()
    }

    pub(super) fn complete(&mut self) -> Option<DosiRecord> {
        let head = std::mem::take(&mut self.head);
        let record = self.pending.pop_front()?;
        if durable(&record) && self.pending.front().and_then(typed_turn).is_none() {
            self.checkpoint();
        }
        (head != Head::Retired).then_some(record)
    }

    pub(super) fn confirmed(&mut self, turn: &str) -> bool {
        let count = self.failed.len();
        self.failed.retain(|failed| failed.item.turn != turn);
        let restored = self.failed.len() != count;
        if self.forget(turn) || restored {
            self.checkpoint();
        }
        restored
    }

    fn index(&self, turn: &str) -> Option<usize> {
        self.pending
            .iter()
            .position(|record| matches!(record, DosiRecord::Ask { item, .. } if item.turn == turn))
    }

    pub(super) fn stopping(&self, turn: &str) -> bool {
        self.requests()
            .any(|record| matches!(record, DosiRecord::Stop { turn: id } if id == turn))
    }

    pub(super) fn stopped(&mut self, turn: &str) {
        if let Some(index) = self
            .pending
            .iter()
            .position(|record| matches!(record, DosiRecord::Stop { turn: id } if id == turn))
        {
            self.remove(index);
            self.checkpoint();
        }
    }

    // A dispatched request and its withdrawal must never both be absent on disk.
    pub(super) fn cancel(&mut self, turn: &str) -> Result<bool> {
        let index = self.index(turn);
        let sent = match index {
            None => true,
            Some(index) if durable(&self.pending[index]) => self.attempted.as_deref() == Some(turn),
            Some(index) => index == 0 && self.head != Head::Ready,
        };
        let slot = self.pending.len().min(1);
        if sent {
            if !self.room(1) {
                return Err(Error::Busy);
            }
            self.pending.insert(
                slot,
                DosiRecord::Stop {
                    turn: turn.to_owned(),
                },
            );
        }
        if (sent || index.is_some_and(|index| durable(&self.pending[index])))
            && let Err(error) = self.save(Change::Withdraw(turn))
        {
            if sent {
                self.pending.remove(slot);
            }
            return Err(error.into());
        }
        self.forget(turn);
        Ok(sent)
    }

    // A receipt or a removed device is authoritative even if storage is unavailable.
    pub(super) fn retract(&mut self, turn: &str) {
        if self.forget(turn) {
            self.checkpoint();
        }
    }

    fn forget(&mut self, turn: &str) -> bool {
        let Some(index) = self.index(turn) else {
            return false;
        };
        let save = durable(&self.pending[index]);
        self.remove(index);
        save
    }

    fn remove(&mut self, index: usize) {
        if index == 0 && self.writing() {
            self.head = Head::Retired;
        } else {
            self.pending.remove(index);
            if index == 0 {
                self.head = Head::Ready;
            }
        }
    }

    pub(super) fn discard_before(&mut self, id: &str) {
        let old = |record: &DosiRecord| matches!(record, DosiRecord::Ask { conversation, .. } if conversation.as_str() < id);
        let count = self.failed.len();
        self.failed
            .retain(|failed| failed.conversation.as_str() >= id);
        let save = self.failed.len() != count
            || self
                .pending
                .iter()
                .any(|record| durable(record) && old(record));
        if self.pending.front().is_some_and(old) {
            self.head = if self.writing() {
                Head::Retired
            } else {
                Head::Ready
            };
        }
        let mut keep_head = self.head == Head::Retired;
        self.pending
            .retain(|record| std::mem::take(&mut keep_head) || !old(record));
        if save {
            self.checkpoint();
        }
    }

    pub(super) fn recovered(&mut self, begin: Option<String>) -> Option<String> {
        if !std::mem::take(&mut self.recovering) {
            return None;
        }
        let uncertain = self.attempted.clone().filter(|turn| {
            matches!(self.pending.front(), Some(DosiRecord::Ask { item, .. }) if item.turn == *turn)
        });
        if let Some(conversation) = begin
            && self
                .requests()
                .filter_map(typed_turn)
                .any(|turn| Some(turn) != uncertain.as_deref())
        {
            self.pending.push_front(DosiRecord::Begin { conversation });
        }
        uncertain
    }
}
