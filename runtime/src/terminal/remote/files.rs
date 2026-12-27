//! The files that this device brings to a session on another computer, one after the other.

use std::collections::VecDeque;

use futures_util::future::BoxFuture;
use tokio::time::Instant;

use super::task::reconnecting;
use crate::{
    Error,
    files::{FileState, SentFile},
    network::{FileUse, RECONNECT_WAIT},
    terminal::{Told, mailbox::Reply},
    text::Text,
};

const MOST_WAITING: usize = 8;

/// A file on its way to the session, and who waits to hear its name there.
pub(super) struct Outgoing {
    pub(super) file: SentFile,
    pub(super) to: FileUse,
    pub(super) done: Reply<String>,
}

impl Outgoing {
    fn size(&self) -> u64 {
        self.file.bytes.len() as u64
    }

    fn is(&self, state: FileState, sent: u64, message: Option<Text>) -> Told {
        Told::File {
            name: self.file.name.clone(),
            state,
            sent,
            total: self.size(),
            message,
        }
    }

    /// What there is to tell of how the file ended.
    pub(super) fn ended(&self, result: &std::result::Result<String, Text>) -> Told {
        match result {
            Ok(_) => self.is(FileState::Sent, self.size(), None),
            Err(reason) => self.is(FileState::Failed, 0, Some(reason.clone())),
        }
    }

    /// Its sender hears what became of it.
    pub(super) fn answer(self, result: std::result::Result<String, Text>) {
        drop(self.done.send(result.map_err(Error::Text)));
    }

    /// Its sender hears why it does not go.
    pub(super) fn refuse(self, reason: Text) {
        drop(self.done.send(Err(Error::Refused(reason))));
    }
}

struct Sending {
    file: Outgoing,
    result: BoxFuture<'static, crate::network::Result<Option<String>>>,
}

#[derive(Default)]
pub(super) struct Files {
    waiting: VecDeque<Outgoing>,
    /// When the waiting files give up on a connection that does not come.
    due: Option<Instant>,
    sending: Option<Sending>,
}

impl Files {
    pub(super) fn is_idle(&self) -> bool {
        self.waiting.is_empty() && self.sending.is_none()
    }

    pub(super) const fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Takes one more file to wait for its turn, unless too many wait already.
    pub(super) fn queue(&mut self, file: Outgoing) {
        if self.waiting.len() >= MOST_WAITING {
            file.refuse(text!(
                "Kodosi still sends earlier files to this session. Send this in a moment."
            ));
        } else if !file.done.is_closed() {
            self.waiting.push_back(file);
        }
    }

    /// The file whose turn it is, if the connection and the screen are there to carry it. While
    /// they are not, the files wait for a while, counted from when the connection was lost, and
    /// then their senders hear that it is not back.
    pub(super) fn next(&mut self, carries: bool, lost_since: Option<Instant>) -> Option<Outgoing> {
        let due = self.due.take();
        if self.sending.is_some() || self.waiting.is_empty() {
            return None;
        }
        let now = Instant::now();
        if due.is_some_and(|due| now >= due) {
            self.refuse(None, &reconnecting());
            return None;
        }
        if !carries {
            // Count only time without a connection or screen. Ignore any healthy file transfer ahead of this one.
            self.due = due.or(Some(lost_since.unwrap_or(now) + RECONNECT_WAIT));
            return None;
        }
        self.waiting.pop_front()
    }

    /// The file is on its way now. Gives what there is to tell of it.
    pub(super) fn send(
        &mut self,
        file: Outgoing,
        result: BoxFuture<'static, crate::network::Result<Option<String>>>,
    ) -> Told {
        let told = file.is(FileState::Sending, 0, None);
        self.sending = Some(Sending { file, result });
        told
    }

    /// How far the file on its way is, if it is the one of this size.
    pub(super) fn progress(&self, sent: u64, total: u64) -> Option<Told> {
        let file = self.sending.as_ref().map(|sending| &sending.file);
        let file = file.filter(|file| file.size() == total)?;
        Some(file.is(FileState::Sending, sent, None))
    }

    /// Waits for the file that is on its way, and gives it back with what came of it.
    pub(super) async fn sent(&mut self) -> (Outgoing, std::result::Result<Option<String>, Text>) {
        let Some(sending) = &mut self.sending else {
            return std::future::pending().await;
        };
        let result = sending.result.as_mut().await;
        match self.sending.take() {
            Some(sending) => (sending.file, result.map_err(|error| error.text())),
            None => std::future::pending().await,
        }
    }

    /// The connection is gone, and with it the file on its way.
    pub(super) fn stop(&mut self) -> Option<Outgoing> {
        self.sending.take().map(|sending| sending.file)
    }

    pub(super) fn refuse(&mut self, only: Option<FileUse>, reason: &Text) {
        for waiting in std::mem::take(&mut self.waiting) {
            if only.is_none_or(|to| waiting.to == to) {
                drop(waiting.done.send(Err(Error::Text(reason.clone()))));
            } else {
                self.waiting.push_back(waiting);
            }
        }
    }
}
