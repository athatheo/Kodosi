use std::time::Duration;

use tokio::time::Instant;

use crate::{
    Event,
    protocol::{EventBody, SessionEntry, SessionStatus},
    terminal::SessionView,
};

pub(super) const PACE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct Catalog {
    sent: Option<(Instant, Listing)>,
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
        if !self.asked
            && let Some((at, sent)) = &self.sent
            && now < *at + PACE
            && !listing.awaited(sent)
        {
            self.waiting = Some((*at + PACE, listing));
            return None;
        }
        self.waiting = None;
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

    fn send(&mut self, listing: Listing, now: Instant) -> Option<Event> {
        if !self.asked && self.sent.as_ref().is_some_and(|(_, sent)| sent == &listing) {
            return None;
        }
        self.asked = false;
        self.sent = Some((now, listing.clone()));
        Some(listing.event())
    }
}

impl Listing {
    fn awaited(&self, sent: &Self) -> bool {
        self.sessions.len() != sent.sessions.len()
            || self
                .sessions
                .iter()
                .zip(&sent.sessions)
                .any(|(entry, before)| {
                    entry.id != before.id
                        || entry.incarnation_id != before.incarnation_id
                        || (entry.status == SessionStatus::Closing
                            && before.status != SessionStatus::Closing)
                        || entry.shown_face != before.shown_face
                        || SessionView::new(entry.face, entry.canvas.as_ref())
                            != SessionView::new(before.face, before.canvas.as_ref())
                })
    }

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
