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
    matches!(record, DosiRecord::Ask { spoken: false, .. })
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Failed {
    pub conversation: String,
    pub item: DosiItem,
    pub notice: DosiItem,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    failed: VecDeque<Failed>,
    attempted: Option<String>,
    requests: VecDeque<DosiRecord>,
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
    uncertain: Option<String>,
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
            .take(MAX_WAITING)
            .collect::<VecDeque<_>>();
        Self {
            path,
            failed: saved.failed,
            recovering: !pending.is_empty(),
            pending,
            uncertain: saved.attempted,
            head: Head::Ready,
        }
    }

    pub(super) fn failures(&self) -> impl Iterator<Item = &Failed> {
        self.failed.iter()
    }

    pub(super) fn failed(&mut self, failure: Failed) {
        self.failed.push_back(failure);
        self.failed.retain_back(MAX_WAITING);
        self.checkpoint();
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
        if save && let Err(error) = self.save() {
            self.pending.pop_back();
            return Err(error.into());
        }
        Ok(self.next())
    }

    fn save(&self) -> io::Result<()> {
        let requests = self.requests().cloned().collect::<VecDeque<_>>();
        if requests.is_empty() && self.failed.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        // Persist the dispatch boundary before the caller hands a request to the network.
        let attempted = if self.recovering {
            self.uncertain.clone()
        } else {
            self.pending.front().and_then(|record| match record {
                DosiRecord::Ask {
                    item,
                    spoken: false,
                    ..
                } if self.head != Head::Retired => Some(item.turn.clone()),
                _ => None,
            })
        };
        let bytes = serde_json::to_vec(&Saved {
            failed: self.failed.clone(),
            attempted,
            requests,
        })?;
        if bytes.len() > MAX_BYTES {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        kodosi_os::fs::write_private(&self.path, &bytes)
    }

    fn checkpoint(&self) {
        if let Err(error) = self.save() {
            tracing::warn!(%error, "Dosi could not update its outgoing messages");
        }
    }

    pub(super) fn next(&mut self) -> Option<DosiRecord> {
        if self.writing() || self.recovering {
            return None;
        }
        let record = self.pending.front()?.clone();
        self.head = Head::Writing;
        Some(record)
    }

    pub(super) fn complete(&mut self, retry: bool) -> Option<DosiRecord> {
        let head = std::mem::take(&mut self.head);
        if retry && head == Head::Writing {
            self.head = Head::Retry;
            return None;
        }
        let record = self.pending.pop_front()?;
        if durable(&record) || self.pending.front().is_some_and(durable) {
            self.checkpoint();
        }
        (head != Head::Retired).then_some(record)
    }

    pub(super) fn confirmed(&mut self, turn: &str) -> bool {
        self.retract(turn);
        let Some(index) = self
            .failed
            .iter()
            .position(|failed| failed.item.turn == turn)
        else {
            return false;
        };
        self.failed.remove(index);
        self.checkpoint();
        true
    }

    // True if a copy might already be on the other computer.
    pub(super) fn retract(&mut self, turn: &str) -> bool {
        let Some(index) = self
            .pending
            .iter()
            .position(|record| matches!(record, DosiRecord::Ask { item, .. } if item.turn == turn))
        else {
            return true;
        };
        let save = durable(&self.pending[index]);
        let attempted =
            self.uncertain.as_deref() == Some(turn) || (index == 0 && self.head != Head::Ready);
        if index == 0 && self.writing() {
            self.head = Head::Retired;
        } else {
            self.pending.remove(index);
            if index == 0 {
                self.head = Head::Ready;
            }
        }
        if save {
            self.checkpoint();
        }
        attempted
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
        let uncertain = self.uncertain.take().filter(|turn| {
            matches!(self.pending.front(), Some(DosiRecord::Ask { item, .. }) if item.turn == *turn)
        });
        if uncertain.is_some() {
            self.pending.pop_front();
        }
        if let Some(conversation) = begin
            && self.requests().next().is_some()
        {
            self.pending.push_front(DosiRecord::Begin { conversation });
        }
        if uncertain.is_some() || self.pending.front().is_some_and(durable) {
            self.checkpoint();
        }
        uncertain
    }
}
