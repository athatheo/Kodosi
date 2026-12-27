//! Write one record at a time to the shared log in order. Save typed messages to disk before
//! sending to prevent loss. Do not resend a message if a computer may have acted on it.

use std::{collections::VecDeque, io, path::PathBuf};

use serde::{Deserialize, Serialize};

use super::{DosiBody, DosiItem, DosiRecord, chat::MAX_WAITING};
use crate::{Error, Result};

const MAX_PENDING: usize = 512;
const EXTRA_REPLY_BYTES: usize = 4 * 1024 * 1024;
const MAX_BYTES: usize = 1024 * 1024;

/// Words that came back to the person, with the reason.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Failed {
    pub conversation: String,
    pub item: DosiItem,
    pub notice: DosiItem,
}

/// What cannot go any more because another chat began.
pub(super) struct Retired {
    /// What came back before.
    pub earlier: VecDeque<Failed>,
    /// Answers without a receipt.
    pub answers: Vec<Failed>,
    /// Typed messages, with whether they may have arrived.
    pub typed: Vec<(DosiItem, bool)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved<Failures = VecDeque<Failed>, Requests = Vec<DosiRecord>> {
    failed: Failures,
    attempted: Option<String>,
    requests: Requests,
}

#[derive(Clone)]
struct Outgoing {
    record: DosiRecord,
    /// The server may have it.
    attempted: bool,
    /// Store only the answer text for another computer. An answer can trigger terminal
    /// input. Repeating it requires the person's explicit choice.
    review: Option<Failed>,
}

impl Outgoing {
    const fn new(record: DosiRecord) -> Self {
        Self {
            record,
            attempted: false,
            review: None,
        }
    }

    fn typed_turn(&self) -> Option<&str> {
        match &self.record {
            DosiRecord::Ask {
                item, voice: None, ..
            } => Some(&item.turn),
            _ => None,
        }
    }

    /// Whether it goes again after a restart. Spoken turns belong to a live talk: a replay could
    /// run an interrupted command, and saving them would delay the first reply.
    fn lasts(&self) -> bool {
        self.typed_turn().is_some()
            || matches!(self.record, DosiRecord::Stop { .. })
            || self.record.answer_id().is_some() && self.review.is_none()
    }

    fn is_on_disk(&self) -> bool {
        self.lasts() || self.review.is_some()
    }

    fn asks(&self, turn: &str) -> bool {
        matches!(&self.record, DosiRecord::Ask { item, .. } if item.turn == turn)
    }

    fn stops(&self, turn: &str) -> bool {
        matches!(&self.record, DosiRecord::Stop { turn: stopped } if stopped == turn)
    }

    fn answers(&self, question: &str) -> bool {
        self.review.is_some() && self.record.answer_id() == Some(question)
    }
}

pub(super) struct Outbox {
    path: PathBuf,
    failed: VecDeque<Failed>,
    /// Whether the server has yet to say what became of a record.
    writing: bool,
    /// That record, unless it was withdrawn meanwhile.
    sending: Option<Outgoing>,
    waiting: VecDeque<Outgoing>,
    /// Nothing goes before the log tells what of an earlier run arrived.
    recovering: bool,
    /// The last change is not on disk.
    unsaved: bool,
}

impl Outbox {
    pub(super) fn open(path: PathBuf) -> Self {
        let saved = std::fs::metadata(&path)
            .ok()
            .filter(|info| info.len() <= MAX_BYTES as u64)
            .and_then(|_| kodosi_os::fs::read_private(&path).ok().flatten())
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .unwrap_or_default();
        let waiting = saved
            .requests
            .into_iter()
            .map(|record| {
                let mut outgoing = Outgoing::new(record);
                outgoing.attempted = saved.attempted.is_some()
                    && outgoing.typed_turn() == saved.attempted.as_deref();
                outgoing
            })
            .filter(Outgoing::lasts)
            .take(MAX_PENDING)
            .collect::<VecDeque<_>>();
        Self {
            path,
            recovering: !waiting.is_empty() || !saved.failed.is_empty(),
            failed: saved.failed,
            writing: false,
            sending: None,
            waiting,
            unsaved: false,
        }
    }

    fn pending(&self) -> impl Iterator<Item = &Outgoing> {
        self.sending.iter().chain(&self.waiting)
    }

    pub(super) fn failures(&self) -> impl Iterator<Item = &Failed> {
        self.failed.iter()
    }

    pub(super) fn requests(&self) -> impl Iterator<Item = &DosiRecord> {
        self.pending()
            .filter(|outgoing| outgoing.lasts())
            .map(|outgoing| &outgoing.record)
    }

    pub(super) const fn recovering(&self) -> bool {
        self.recovering
    }

    pub(super) const fn writing(&self) -> bool {
        self.writing
    }

    pub(super) fn stopping(&self, turn: &str) -> bool {
        self.pending().any(|outgoing| outgoing.stops(turn))
    }

    /// The words came back to the person, instead of the requests of `turns`.
    pub(super) fn fail(&mut self, turns: &[String], failures: Vec<Failed>) {
        let mut changed = !failures.is_empty() || self.unsaved;
        for turn in turns {
            changed |= self.remove(|outgoing| outgoing.asks(turn));
        }
        if changed {
            self.failed
                .retain(|old| !failures.iter().any(|new| new.item.turn == old.item.turn));
            self.failed.extend(failures);
            self.failed.retain_back(MAX_WAITING);
            self.checkpoint();
        }
    }

    /// Queues the records, or none of them if they cannot be saved.
    fn add<const COUNT: usize>(&mut self, mut records: [Outgoing; COUNT]) -> Result<()> {
        if self.pending().count() + COUNT > MAX_PENDING {
            return Err(Error::Busy);
        }
        // One that goes at once is saved as one that may arrive, so that one save is enough.
        records[0].attempted = !self.writing && !self.recovering && self.waiting.is_empty();
        let save = records.iter().any(Outgoing::is_on_disk);
        let before = self.waiting.len();
        self.waiting.extend(records);
        if save && let Err(error) = self.save() {
            self.waiting.truncate(before);
            return Err(error.into());
        }
        Ok(())
    }

    pub(super) fn push(&mut self, mut record: DosiRecord) -> Result<()> {
        let extra = record.extra_reply_bytes();
        if extra > 0 {
            let queued = self
                .pending()
                .map(|outgoing| outgoing.record.extra_reply_bytes())
                .sum::<usize>();
            if queued + extra > EXTRA_REPLY_BYTES {
                record.shorten_reply();
            }
        }
        self.add([Outgoing::new(record)])
    }

    pub(super) fn begin_with(&mut self, conversation: String, request: DosiRecord) -> Result<()> {
        self.add([
            Outgoing::new(DosiRecord::Begin { conversation }),
            Outgoing::new(request),
        ])
    }

    pub(super) fn answer(&mut self, item: DosiItem, review: Failed) -> Result<()> {
        let answers = self.pending().filter(|outgoing| outgoing.review.is_some());
        if answers.count() >= MAX_WAITING
            || self.pending().any(|outgoing| outgoing.answers(&item.id))
        {
            return Err(Error::Busy);
        }
        let before = self.failed.clone();
        self.failed.retain(|failed| failed.item.turn != item.id);
        let conversation = review.conversation.clone();
        let added = self.add([Outgoing {
            review: Some(review),
            ..Outgoing::new(DosiRecord::Item { conversation, item })
        }]);
        if added.is_err() {
            self.failed = before;
        }
        added
    }

    fn save(&mut self) -> io::Result<()> {
        let reviews = self.pending().filter_map(|sent| sent.review.as_ref());
        let bytes = serde_json::to_vec(&Saved {
            failed: self.failed.iter().chain(reviews).collect::<Vec<_>>(),
            attempted: self
                .pending()
                .filter(|sent| sent.attempted)
                .find_map(Outgoing::typed_turn)
                .map(str::to_owned),
            requests: self.requests().collect::<Vec<_>>(),
        })?;
        if bytes.len() > MAX_BYTES {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        kodosi_os::fs::write_private_queue(&self.path, &bytes)?;
        self.unsaved = false;
        Ok(())
    }

    /// Saves what is known by now anyway. If that fails, it is saved before the next record goes.
    fn checkpoint(&mut self) {
        let saved = if self.failed.is_empty() && !self.pending().any(Outgoing::is_on_disk) {
            match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            self.save()
        };
        self.unsaved = saved.is_err();
        if let Err(error) = saved {
            tracing::warn!(%error, "Dosi could not update its outgoing messages");
        }
    }

    /// The record to write now. An error says that it cannot be marked as one that may arrive.
    pub(super) fn next(&mut self) -> io::Result<Option<DosiRecord>> {
        if self.writing || self.recovering {
            return Ok(None);
        }
        let first = self.waiting.front_mut();
        let marked = first.is_none_or(|first| std::mem::replace(&mut first.attempted, true));
        let marks = !marked && self.waiting[0].typed_turn().is_some();
        if (marks || self.unsaved)
            && let Err(error) = self.save()
        {
            if let Some(first) = self.waiting.front_mut() {
                first.attempted = marked;
            }
            return Err(error);
        }
        self.sending = self.waiting.pop_front();
        self.writing = self.sending.is_some();
        Ok(self.sending.as_ref().map(|sending| sending.record.clone()))
    }

    /// The server has the record. Returns it, unless it was withdrawn meanwhile.
    pub(super) fn written(&mut self) -> Option<DosiRecord> {
        self.writing = false;
        let sent = self.sending.take()?;
        let next_saves = |next: &Outgoing| next.typed_turn().is_some() && !next.attempted;
        if sent.is_on_disk() && !self.waiting.front().is_some_and(next_saves) {
            self.checkpoint();
        }
        Some(sent.record)
    }

    /// The server did not take the record. It waits for another try, or is returned for good. The
    /// caller saves what the person gets back of a request with `fail`.
    pub(super) fn refused(&mut self, retry: bool) -> Option<DosiRecord> {
        self.writing = false;
        let mut refused = self.sending.take()?;
        if retry {
            // The asking computer takes an answer only once, so a second try cannot type its keys again.
            self.waiting.push_front(refused);
            return None;
        }
        if let Some(review) = refused.review.take() {
            self.failed.push_back(review);
            self.failed.retain_back(MAX_WAITING);
            self.checkpoint();
        }
        Some(refused.record)
    }

    fn take(&mut self, wanted: impl Fn(&Outgoing) -> bool) -> Option<Outgoing> {
        self.sending.take_if(|sending| wanted(sending)).or_else(|| {
            let at = self.waiting.iter().position(wanted)?;
            self.waiting.remove(at)
        })
    }

    /// Says whether that changes what is on disk.
    fn remove(&mut self, wanted: impl Fn(&Outgoing) -> bool) -> bool {
        self.take(wanted)
            .is_some_and(|removed| removed.is_on_disk())
    }

    /// The log has the request. Says whether it had come back to the person.
    pub(super) fn confirmed(&mut self, turn: &str) -> bool {
        let before = self.failed.len();
        self.failed.retain(|failed| failed.item.turn != turn);
        let restored = self.failed.len() != before;
        if self.remove(|outgoing| outgoing.asks(turn)) || restored {
            self.checkpoint();
        }
        restored
    }

    /// The log has an answer. Says whether it was on its way from here, or had come back.
    pub(super) fn confirm_answer(&mut self, conversation: &str, question: &str) -> bool {
        // A read can carry the receipt before the write itself returns.
        let before = self.failed.len();
        if !self.remove(|outgoing| outgoing.answers(question)) {
            self.failed.retain(|failed| {
                failed.conversation != conversation || failed.item.turn != question
            });
            if self.failed.len() == before {
                return false;
            }
        }
        self.checkpoint();
        true
    }

    /// The log has the withdrawal.
    pub(super) fn stopped(&mut self, turn: &str) {
        if self.remove(|outgoing| outgoing.stops(turn)) {
            self.checkpoint();
        }
    }

    pub(super) fn retract(&mut self, turn: &str) {
        if self.remove(|outgoing| outgoing.asks(turn)) {
            self.checkpoint();
        }
    }

    /// Takes a request back. Says whether it may have arrived, so that a withdrawal follows it.
    pub(super) fn cancel(&mut self, turn: &str) -> Result<bool> {
        let before = (self.sending.clone(), self.waiting.clone());
        let request = self.take(|outgoing| outgoing.asks(turn));
        let sent = request.as_ref().is_none_or(|request| request.attempted);
        if sent {
            self.waiting.push_front(Outgoing::new(DosiRecord::Stop {
                turn: turn.to_owned(),
            }));
        }
        // If a request may have reached its destination, keep it or its withdrawal on disk.
        // Unsent requests cancelled locally must stay cancelled.
        let saved = if self.pending().count() > MAX_PENDING {
            Err(Error::Busy)
        } else if sent || request.is_some_and(|request| request.lasts()) {
            self.save().map_err(Error::from)
        } else {
            Ok(())
        };
        if let Err(error) = saved {
            (self.sending, self.waiting) = before;
            return Err(error);
        }
        Ok(sent)
    }

    /// Nothing goes to a chat before `id` any more. The caller saves what it keeps with `fail`.
    pub(super) fn retire(&mut self, id: &str) -> Retired {
        let is_old = |outgoing: &Outgoing| match &outgoing.record {
            DosiRecord::Ask { conversation, .. } => conversation.as_str() < id,
            DosiRecord::Item { conversation, .. } => {
                outgoing.review.is_some() && conversation.as_str() < id
            }
            _ => false,
        };
        let sending = self.sending.take_if(|sending| is_old(sending));
        let (old, waiting): (VecDeque<_>, _) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(is_old);
        self.waiting = waiting;
        let mut retired = Retired {
            earlier: std::mem::take(&mut self.failed),
            answers: Vec::new(),
            typed: Vec::new(),
        };
        for old in sending.into_iter().chain(old) {
            if let Some(review) = old.review {
                retired.answers.push(review);
            } else if let DosiRecord::Ask {
                item, voice: None, ..
            } = old.record
            {
                retired.typed.push((item, old.attempted));
            }
        }
        self.unsaved |=
            !retired.earlier.is_empty() || !retired.answers.is_empty() || !retired.typed.is_empty();
        retired
    }

    /// The server lost its records. What lasts goes again after the new log was read.
    pub(super) fn reset(&mut self) {
        self.writing = false;
        for outgoing in self
            .sending
            .take()
            .into_iter()
            .chain(std::mem::take(&mut self.waiting))
        {
            if outgoing.lasts() {
                self.waiting.push_back(outgoing);
            } else if let Some(review) = outgoing.review {
                self.failed.push_back(review);
            }
        }
        // Even an empty outbox can receive a withdrawal while the old chat is on screen.
        self.recovering = true;
    }

    /// The log was read, so the rest can go. Returns the request that may have arrived although
    /// the log does not have it.
    pub(super) fn recovered(&mut self, begin: Option<String>) -> Option<String> {
        self.recovering = false;
        let uncertain = self
            .waiting
            .iter()
            .find(|outgoing| outgoing.attempted)
            .and_then(Outgoing::typed_turn)
            .map(str::to_owned);
        // Without it, the other devices drop everything that is written to this chat.
        if let Some(conversation) = begin {
            self.waiting
                .push_front(Outgoing::new(DosiRecord::Begin { conversation }));
        }
        uncertain
    }
}

impl DosiRecord {
    pub(super) fn answer_id(&self) -> Option<&str> {
        if let Self::Item { item, .. } = self
            && let DosiBody::Question {
                answer: Some(choices),
                ..
            } = &item.body
            && !choices.is_empty()
        {
            return Some(&item.id);
        }
        None
    }
}
