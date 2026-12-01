use std::collections::{BTreeSet, HashMap};

use serde_json::Value;
use tokio::time::{Duration, Instant};
use uuid::Uuid;

use super::{Completion, MAX_JOBS, MAX_SESSIONS, Runtime};
use crate::{Command, Error, EventBody, Result, protocol::SessionDetail};

/// Agents change what they say about their work as they go, so while one works, a device asks its
/// computer again this often, and once more after it stops.
const WHILE_WORKING: Duration = Duration::from_secs(30);
/// Some programs never say that they work.
const NOW_AND_THEN: Duration = Duration::from_mins(10);

#[derive(Default)]
pub(super) struct DetailAsk {
    pub(super) asking: bool,
    pub(super) asked: BTreeSet<Uuid>,
    pub(super) answered: Option<Instant>,
    /// An agent worked when the computer was asked, or it did not answer, or there is news of its
    /// sessions.
    pub(super) soon: bool,
    /// The computer did not answer, so it is asked again only when that is due, also about new
    /// sessions.
    pub(super) failed: bool,
}

impl Runtime {
    #[cfg(feature = "host")]
    pub(super) fn session_details(&self) -> Vec<SessionDetail> {
        self.local
            .iter()
            .map(|(id, local)| SessionDetail {
                session_id: id.to_string(),
                working_dir: local
                    .entry
                    .working_dir
                    .clone()
                    .filter(|folder| crate::terminal::is_valid_folder(folder)),
                summary: super::activity(&local.entry).and_then(|words| {
                    crate::terminal::display_text(&words, SessionDetail::MOST_CHARS)
                }),
                program: local.entry.program.clone(),
            })
            .take(MAX_SESSIONS)
            .collect()
    }

    #[cfg(not(feature = "host"))]
    #[expect(clippy::unused_self, reason = "a viewer hosts no sessions")]
    pub(super) const fn session_details(&self) -> Vec<SessionDetail> {
        Vec::new()
    }

    pub(super) fn ask_details(&mut self) {
        let Some(identity) = self.network.identity().filter(|identity| identity.enrolled) else {
            return;
        };
        let mut computers = HashMap::<String, (BTreeSet<Uuid>, BTreeSet<Uuid>, bool)>::new();
        for (id, entry) in &self.remotes {
            let Some(host) = entry
                .host_device_id
                .clone()
                .filter(|host| entry.is_owner && *host != identity.device_id)
            else {
                continue;
            };
            let (online, unstreamed, working) = computers.entry(host).or_default();
            if self.host_online(*id) {
                online.insert(*id);
                if !self.streams(*id) {
                    unstreamed.insert(*id);
                    *working |= !self.holds_view(*id) && super::works(entry);
                }
            }
        }
        self.detail_asks
            .retain(|device, ask| ask.asking || computers.contains_key(device));
        let now = Instant::now();
        let mut room = MAX_JOBS.saturating_sub(self.jobs.len());
        for (device, (online, unstreamed, working)) in computers {
            let ask = self.detail_asks.entry(device.clone()).or_default();
            ask.asked.retain(|id| online.contains(id));
            let due = ask.answered.is_some_and(|answered| {
                now >= answered
                    + if working || ask.soon {
                        WHILE_WORKING
                    } else {
                        NOW_AND_THEN
                    }
            });
            if room == 0
                || ask.asking
                || unstreamed.is_empty()
                || (ask.failed || unstreamed.is_subset(&ask.asked)) && !due
            {
                continue;
            }
            let Ok(request) = serde_json::to_value(Command::ListSessionDetails {
                request_id: Uuid::now_v7().to_string(),
            }) else {
                continue;
            };
            ask.asking = true;
            ask.asked = online;
            ask.soon = working;
            room -= 1;
            let network = self.network.clone();
            self.spawn(async move {
                let result = network
                    .ask_computer(&device, request)
                    .await
                    .map_err(Error::from);
                Completion::SessionDetails { device, result }
            });
        }
    }

    /// The list came again, as when this device comes back to the network, and the sessions may
    /// have changed meanwhile.
    pub(super) fn ask_details_again(&mut self) {
        for ask in self.detail_asks.values_mut() {
            ask.soon = true;
        }
        self.ask_details();
    }

    /// The service tells of a session when its program starts, works, stops or ends, and what the
    /// session shows changes with that. A view of the session tells this device by itself.
    pub(super) fn ask_details_after_news(&mut self, id: Uuid) {
        if !self.holds_view(id)
            && let Some(ask) = self
                .remotes
                .get(&id)
                .and_then(|entry| entry.host_device_id.as_ref())
                .and_then(|host| self.detail_asks.get_mut(host))
        {
            ask.soon = true;
        }
        self.ask_details();
    }

    pub(super) fn details_answered(&mut self, device: &str, result: Result<Value>) {
        let Some(ask) = self.detail_asks.get_mut(device) else {
            return;
        };
        ask.asking = false;
        ask.answered = Some(Instant::now());
        let details = result.and_then(details_of);
        ask.failed = details.is_err();
        match details {
            Ok(details) => self.learn_details(device, details),
            Err(error) => {
                ask.soon = true;
                tracing::debug!(%error, "another computer did not tell about its sessions");
            }
        }
        self.ask_details();
    }

    fn learn_details(&mut self, device: &str, details: Vec<SessionDetail>) {
        let mut told = details
            .into_iter()
            .filter_map(|detail| Some((Uuid::parse_str(&detail.session_id).ok()?, detail)))
            .collect::<HashMap<_, _>>();
        let ids = self
            .remotes
            .iter()
            .filter(|(id, entry)| {
                entry.is_owner
                    && entry.host_device_id.as_deref() == Some(device)
                    && !self.streams(**id)
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        let mut changed = false;
        for id in ids {
            let detail = told.remove(&id);
            let viewed = self.holds_view(id);
            let shared = self
                .listed
                .get(&id)
                .filter(|listed| listed.online)
                .map(|listed| (listed.incarnation_id.to_string(), listed.status.clone()));
            let Some(entry) = self.remotes.get_mut(&id) else {
                continue;
            };
            if let Some(folder) = detail
                .as_ref()
                .and_then(|detail| detail.working_dir.clone())
                && entry.working_dir.as_ref() != Some(&folder)
            {
                entry.working_dir = Some(folder);
                changed = true;
            }
            // A paused view keeps its title, which tells whether an agent that reports nothing
            // still works.
            if viewed {
                continue;
            }
            let (title, program) =
                detail.map_or((None, None), |detail| (detail.summary, detail.program));
            if entry.title != title || entry.title_program != program {
                entry.title = title;
                entry.title_program = program;
                let status = shared
                    .filter(|(incarnation, _)| *incarnation == entry.incarnation_id)
                    .and_then(|(_, status)| status);
                super::forget_stale_title(entry, status.as_ref());
                changed = true;
            }
        }
        if changed {
            self.publish_catalog();
        }
    }
}

fn details_of(answer: Value) -> Result<Vec<SessionDetail>> {
    match EventBody::new(answer) {
        Ok(EventBody::SessionResult {
            details: Some(details),
            ..
        }) if details.len() <= MAX_SESSIONS && details.iter().all(SessionDetail::is_valid) => {
            Ok(details)
        }
        Ok(EventBody::SessionError { message, .. }) => Err(Error::Text(message)),
        _ => Err(Error::Text(crate::protocol::other_version())),
    }
}
