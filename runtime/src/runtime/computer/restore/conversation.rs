//! What a session remembers of the conversation that its agent has.

use std::time::Duration;

use tokio::time::Instant;

use super::Saved;
use crate::agents::AgentLine;

const ENDED_GRACE: Duration = Duration::from_secs(10);

const ASK_AGAIN: Duration = Duration::from_secs(10);

const ASK_AGAIN_KNOWN: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(in crate::runtime::computer) struct Conversation {
    /// What the session came back with, until its agent shows a conversation here. One that does not
    /// come up is not forgotten: the session comes back with it the next time too.
    returning: Option<Saved>,
    /// The last line that named a conversation, also for a moment after its agent ended.
    line: Option<AgentLine>,
    listing: Option<AgentLine>,
    ended: Option<Instant>,
    asking: bool,
    asked: Option<Instant>,
}

impl Conversation {
    pub(in crate::runtime::computer) fn returns_with(&mut self, saved: Saved) {
        self.returning = Some(saved);
    }

    /// What the session came back with, if not even this `fresh` line tells that its agent is up.
    pub(in crate::runtime::computer) fn still_returning(
        &self,
        fresh: Option<&AgentLine>,
    ) -> Option<&Saved> {
        let up = fresh.is_some_and(|fresh| fresh.conversation.is_some());
        self.returning.as_ref().filter(|_| !up)
    }

    pub(in crate::runtime) fn ask(&mut self, now: Instant) -> bool {
        let wait = if self.line.is_some() {
            ASK_AGAIN_KNOWN
        } else {
            ASK_AGAIN
        };
        if self.asking
            || self
                .asked
                .is_some_and(|asked| now.duration_since(asked) < wait)
        {
            return false;
        }
        self.asking = true;
        self.asked = Some(now);
        true
    }

    pub(in crate::runtime) fn found(&mut self, line: Option<AgentLine>) {
        self.asking = false;
        match line {
            Some(line) if line.conversation.is_some() => {
                self.line = Some(line);
                self.ended = None;
                self.returning = None;
            }
            Some(line) => self.listing = Some(line),
            None => {}
        }
    }

    pub(in crate::runtime) fn choices_changed(&mut self) {
        self.asked = None;
    }

    pub(in crate::runtime) fn program_changed(&mut self, ended: bool, now: Instant) {
        self.asked = None;
        self.listing = None;
        if ended && self.line.is_some() {
            self.ended.get_or_insert(now);
        } else {
            self.line = None;
            self.ended = None;
        }
    }

    /// Whether the agent shows this conversation now.
    pub(in crate::runtime) fn shows(&self, id: &str) -> bool {
        let line = self.line.as_ref().filter(|_| self.ended.is_none());
        line.and_then(|line| line.conversation.as_deref()) == Some(id)
    }

    /// The line that brings the agent back: the one that it has now, if that names a conversation.
    pub(in crate::runtime) fn line_back(
        &self,
        fresh: Option<AgentLine>,
        now: Instant,
    ) -> Option<AgentLine> {
        let is_past = |ended| now.duration_since(ended) >= ENDED_GRACE;
        let known = self
            .line
            .as_ref()
            .filter(|_| !self.ended.is_some_and(is_past));
        match fresh {
            Some(fresh) if fresh.conversation.is_some() => Some(fresh),
            fresh => known.cloned().or(fresh).or_else(|| self.listing.clone()),
        }
    }
}
