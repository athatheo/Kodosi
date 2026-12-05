use std::time::Duration;

use tokio::time::Instant;

use crate::{
    Event,
    protocol::{EventBody, SessionEntry, SessionStatus},
};

pub(super) const PACE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct Catalog {
    sent: Option<Listing>,
    sent_at: Option<Instant>,
    waiting: Option<(Instant, Listing)>,
    asked: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Listing {
    pub(super) user: Option<String>,
    pub(super) epoch: u64,
    pub(super) sessions: Vec<SessionEntry>,
}

impl Catalog {
    pub(super) fn ask(&mut self) {
        self.asked = true;
    }

    pub(super) fn changed(&mut self, listing: Listing, now: Instant) -> Option<Event> {
        if self.awaited(&listing) {
            self.waiting = None;
            return self.send(listing, now);
        }
        if let Some((_, waiting)) = &mut self.waiting {
            *waiting = listing;
            return None;
        }
        if let Some(due) = self.sent_at.map(|at| at + PACE).filter(|due| now < *due) {
            self.waiting = Some((due, listing));
            return None;
        }
        self.send(listing, now)
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.waiting.as_ref().map(|(due, _)| *due)
    }

    pub(super) fn take_due(&mut self, now: Instant) -> Option<Event> {
        self.due()
            .is_some_and(|due| due <= now)
            .then(|| self.take(now))
            .flatten()
    }

    pub(super) fn take(&mut self, now: Instant) -> Option<Event> {
        let (_, listing) = self.waiting.take()?;
        self.send(listing, now)
    }

    fn awaited(&self, listing: &Listing) -> bool {
        let Some(sent) = &self.sent else {
            return false;
        };
        listing.sessions.len() != sent.sessions.len()
            || listing.sessions.iter().any(|entry| {
                let Some(before) = sent.sessions.iter().find(|before| before.id == entry.id) else {
                    return true;
                };
                (entry.status == SessionStatus::Closing && before.status != SessionStatus::Closing)
                    || entry.shown_face != before.shown_face
                    || entry.face != before.face
                    || !crate::canvas::shows_alike(entry.canvas.as_ref(), before.canvas.as_ref())
            })
    }

    fn send(&mut self, listing: Listing, now: Instant) -> Option<Event> {
        if !self.asked && self.sent.as_ref() == Some(&listing) {
            return None;
        }
        self.asked = false;
        self.sent_at = Some(now);
        self.sent = Some(listing.clone());
        Some(listing.event())
    }
}

impl Listing {
    pub(super) fn event(self) -> Event {
        Event {
            account_user_id: self.user,
            account_epoch: self.epoch,
            event: EventBody::SessionsSnapshot {
                sessions: self.sessions,
            },
            recipient: None,
        }
    }
}
