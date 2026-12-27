//! The list of sessions as the apps get it, put together again after each change.

use std::{collections::HashMap, time::Duration};

use tokio::time::Instant;
use uuid::Uuid;

use super::{
    entry::{calls, reachable, reads_title, reported_by_host, show, sign},
    groups,
};
use crate::runtime::Runtime;
use crate::{
    Event,
    network::SavedSignIn,
    protocol::{EventBody, SessionComputer, SessionEntry, SessionStatus},
    terminal::{SessionView, Waiting},
};

pub(in crate::runtime) const PACE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(in crate::runtime) struct Catalog {
    /// The list that the apps have, and when it went out.
    sent: Option<(Instant, Listing)>,
    /// A newer one and its turn. It goes out earlier if there is other news, which may build on it.
    waiting: Option<(Instant, Listing)>,
    /// When a list was put together last, and when it has to be again. Nothing builds on that one.
    made: Option<Instant>,
    outdated: Option<Instant>,
    /// Whether the last list was complete.
    complete: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::runtime) struct Listing {
    pub(in crate::runtime) user: Option<String>,
    pub(in crate::runtime) epoch: u64,
    pub(in crate::runtime) sessions: Vec<SessionEntry>,
    pub(in crate::runtime) computers: Vec<SessionComputer>,
    pub(in crate::runtime) complete: bool,
}

impl Catalog {
    pub(in crate::runtime) fn changed(&mut self, listing: Listing, now: Instant) -> Option<Event> {
        (self.made, self.outdated) = (Some(now), None);
        self.complete = listing.complete;
        if let Some((at, sent)) = &self.sent
            && now < *at + PACE
            && !listing.awaited(sent)
        {
            self.waiting = Some((*at + PACE, listing));
            return None;
        }
        self.waiting = None;
        self.send(listing, now)
    }

    /// Something changed that can wait for its turn, such as the title of an agent at work, which
    /// changes many times a second.
    pub(in crate::runtime) fn changes_soon(&mut self, now: Instant) {
        let turn = self.made.map_or(now, |made| made + PACE);
        self.outdated.get_or_insert(turn);
    }

    /// Whether the list has to be put together again now.
    pub(in crate::runtime) fn is_outdated(&self, now: Instant) -> bool {
        self.outdated.is_some_and(|due| due <= now)
    }

    pub(in crate::runtime) fn due(&self) -> Option<Instant> {
        let waiting = self.waiting.as_ref().map(|(due, _)| *due);
        waiting.into_iter().chain(self.outdated).min()
    }

    pub(in crate::runtime) fn take_due(&mut self, now: Instant) -> Option<Event> {
        let (due, _) = self.waiting.as_ref()?;
        if *due > now {
            return None;
        }
        self.take(now)
    }

    pub(in crate::runtime) fn take(&mut self, now: Instant) -> Option<Event> {
        let (_, listing) = self.waiting.take()?;
        self.send(listing, now)
    }

    fn send(&mut self, listing: Listing, now: Instant) -> Option<Event> {
        if self.sent.as_ref().is_some_and(|(_, sent)| sent == &listing) {
            return None;
        }
        self.sent = Some((now, listing.clone()));
        Some(listing.event())
    }
}

impl Listing {
    fn awaited(&self, sent: &Self) -> bool {
        self.complete != sent.complete
            || self.sessions.len() != sent.sessions.len()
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
                        || entry.window.is_some() != before.window.is_some()
                        || SessionView::new(entry.face, entry.canvas.as_ref())
                            != SessionView::new(before.face, before.canvas.as_ref())
                })
    }

    pub(in crate::runtime) fn event(self) -> Event {
        Event {
            account_user_id: self.user,
            account_epoch: self.epoch,
            event: EventBody::SessionsSnapshot {
                sessions: self.sessions,
                computers: self.computers,
                complete: self.complete,
            },
            recipient: None,
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn session_entries(&self) -> impl Iterator<Item = SessionEntry> {
        let remotes = self.remotes.all().filter(|remote| !remote.listed.dosi);
        remotes
            .map(|remote| self.remote_entry(remote))
            .chain(self.local_entries())
    }

    pub(in crate::runtime) fn entry(&self, id: Uuid) -> Option<SessionEntry> {
        let remote = || Some(self.remote_entry(self.remotes.get(id)?));
        self.local_entry(id).or_else(remote)
    }

    pub(in crate::runtime) fn entries(&self) -> Vec<SessionEntry> {
        let mut entries: Vec<_> = self.session_entries().collect();
        entries.sort_by_cached_key(|entry| {
            let id = Uuid::parse_str(&entry.id).unwrap_or_default();
            self.remotes.get(id).map_or(id, |remote| remote.place)
        });
        for entry in &mut entries {
            if entry.message.is_none() {
                entry.message = self.inputs.notice(&entry.id);
            }
        }
        entries
    }

    pub(in crate::runtime) fn publish_catalog(&mut self) {
        self.before_listing();
        let entries = self.entries();
        let watched = self.watched();
        let now = tokio::time::Instant::now();
        for entry in &entries {
            let id = &entry.id;
            let looked = watched.contains(id);
            let spinning = if entry.program_status.is_some() {
                Some(false)
            } else {
                reads_title(entry).then_some(entry.working)
            };
            if self.attention.spinner_stopped(id, spinning) && calls(entry) && !looked {
                self.attention.mark_here(id);
            }
            if !reported_by_host(entry) && reachable(entry) {
                self.attention
                    .observe(id, entry.waiting, calls(entry), looked, now);
            }
        }
        self.attention
            .retain(&entries.iter().map(|entry| entry.id.as_str()).collect());
        self.faces.follow(self.scope.user.as_deref(), &entries);
        self.drafts.follow(self.scope.user.as_deref(), &entries);
        self.absent_code_drafts(&entries);
        self.order.follow(self.scope.user.as_deref(), &entries);
        self.listed_here(&entries);
        let listing = self.listing(entries);
        self.follow_targets(&listing.sessions);
        self.send_list(|catalog, now| catalog.changed(listing, now));
        self.tell_dosi_canvases();
        self.call_started();
    }

    /// Tells the apps when the list gets complete, and when it is not any more.
    pub(in crate::runtime) fn follow_completeness(&mut self) {
        if self.catalog.complete != self.lists_all() {
            self.publish_catalog();
        }
    }

    /// Whether no session is missing. Those of this computer are back after a start, and the server
    /// named the others on the connection that this computer has now, or nobody is signed in who
    /// could have others.
    pub(in crate::runtime) fn lists_all(&self) -> bool {
        let others = if self.is_trusted() {
            self.remotes.is_listed_on(self.network.link().connection())
        } else {
            self.network.saved_sign_in() == SavedSignIn::Settled
        };
        others && self.is_back()
    }

    /// Puts the list together as the apps get it.
    pub(in crate::runtime) fn listing(&self, mut sessions: Vec<SessionEntry>) -> Listing {
        let user = self.scope.user.as_deref();
        for entry in &mut sessions {
            entry.attention = self.attention.signed(&entry.id);
            entry.unread = self.unread.contains(&entry.id);
            entry.sign = sign(entry);
            entry.needs_you =
                entry.waiting == Some(Waiting::Blocked) && calls(entry) && reachable(entry);
            self.faces.present(user, entry);
            show(entry, self.online);
        }
        let computers = groups::computers(&sessions, &self.order.ranks(user));
        let folders = computers.iter().flat_map(|computer| &computer.folders);
        let shown = folders.flat_map(|folder| &folder.session_ids);
        let places = shown
            .enumerate()
            .map(|(place, id)| (id.as_str(), place))
            .collect::<HashMap<_, _>>();
        sessions.sort_by_key(|entry| {
            let place = places.get(entry.id.as_str());
            place.copied().unwrap_or(usize::MAX)
        });
        Listing {
            user: self.scope.user.clone(),
            epoch: self.scope.epoch,
            sessions,
            computers,
            complete: self.lists_all(),
        }
    }
}
