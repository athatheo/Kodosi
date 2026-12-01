use std::{
    collections::{BTreeSet, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
};

use serde_json::Value;
use tokio::{
    sync::watch,
    time::{Duration, Instant},
};
use uuid::Uuid;

use super::{Completion, MAX_JOBS, MAX_SESSIONS, Runtime};
use crate::{Command, Error, EventBody, Result, protocol::SessionDetail};

/// A computer holds a request until what its sessions show changes, so the next request waits this
/// long, which joins a burst of changes into one answer.
const GAP: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LAST_RETRY: Duration = Duration::from_mins(5);

/// What this device knows of what the sessions of the person's other computers show, and the
/// version of what its own sessions show.
pub(super) struct Details {
    pub(super) watches: HashMap<String, DetailWatch>,
    /// An app of this device was on the screen at the last look.
    shown: bool,
    version: watch::Sender<u64>,
}

impl Details {
    pub(super) fn new(version: watch::Sender<u64>) -> Self {
        Self {
            watches: HashMap::new(),
            shown: false,
            version,
        }
    }
}

/// What this device knows of one of the person's other computers: the version of what that
/// computer's sessions show, and when it may ask again.
#[derive(Default)]
pub(super) struct DetailWatch {
    pub(super) asking: bool,
    pub(super) version: Option<u64>,
    next: Option<Instant>,
    failures: u32,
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

    /// The version of what this computer's sessions show. The requests of other devices that
    /// wait for a change hear of a new one.
    pub(super) fn note_details(&self, details: &[SessionDetail]) -> u64 {
        let mut hasher = DefaultHasher::new();
        details.hash(&mut hasher);
        let version = hasher.finish();
        self.details
            .version
            .send_if_modified(|current| std::mem::replace(current, version) != version);
        version
    }

    /// While an app of this device is on the screen, it keeps one request open to each of the
    /// person's other computers that has sessions of theirs that this device does not stream. A
    /// streamed session tells its title by itself, and nobody looks at a list off the screen.
    pub(super) fn watch_details(&mut self) {
        let on_screen = self.on_screen();
        if on_screen && !self.details.shown {
            for watch in self.details.watches.values_mut() {
                watch.next = None;
                watch.failures = 0;
            }
        }
        self.details.shown = on_screen;
        if !on_screen {
            return;
        }
        let Some(computers) = self.detailed_computers() else {
            return;
        };
        self.details
            .watches
            .retain(|device, watch| watch.asking || computers.contains(device));
        self.ask_details(computers, true);
    }

    /// The CLI and Dosi read the list while no app is on the screen, so a list from them asks
    /// each computer once.
    pub(super) fn refresh_details(&mut self) {
        if !self.on_screen()
            && let Some(computers) = self.detailed_computers()
        {
            self.ask_details(computers, false);
        }
    }

    /// A request that waits for room among the jobs goes out when a job ends, not at a past time.
    pub(super) fn details_due(&self) -> Option<Instant> {
        let now = Instant::now();
        self.details
            .shown
            .then(|| {
                self.details
                    .watches
                    .values()
                    .filter(|watch| !watch.asking)
                    .filter_map(|watch| watch.next)
                    .filter(|next| *next > now)
                    .min()
            })
            .flatten()
    }

    fn on_screen(&self) -> bool {
        !self.network.inner.link.in_background()
            && self
                .visible
                .values()
                .any(|shown| shown.on_screen && !shown.lifetime.is_cancelled())
    }

    fn detailed_computers(&self) -> Option<BTreeSet<String>> {
        let identity = self
            .network
            .identity()
            .filter(|identity| identity.enrolled)?;
        Some(
            self.remotes
                .iter()
                .filter(|(id, entry)| {
                    entry.is_owner && self.host_online(**id) && !self.streams(**id)
                })
                .filter_map(|(_, entry)| entry.host_device_id.clone())
                .filter(|host| *host != identity.device_id)
                .collect(),
        )
    }

    /// A held request names the version that this device has, and the computer answers when its
    /// sessions show something else.
    fn ask_details(&mut self, computers: BTreeSet<String>, hold: bool) {
        let now = Instant::now();
        let mut room = MAX_JOBS.saturating_sub(self.jobs.len());
        for device in computers {
            let watch = self.details.watches.entry(device.clone()).or_default();
            if room == 0 || watch.asking || watch.next.is_some_and(|next| next > now) {
                continue;
            }
            let Ok(request) = serde_json::to_value(Command::ListSessionDetails {
                request_id: Uuid::now_v7().to_string(),
                after: watch.version.filter(|_| hold),
            }) else {
                continue;
            };
            watch.asking = true;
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

    pub(super) fn details_answered(&mut self, device: &str, result: Result<Value>) {
        let Some(watch) = self.details.watches.get_mut(device) else {
            return;
        };
        watch.asking = false;
        let now = Instant::now();
        match result.and_then(details_of) {
            Ok((version, details)) => {
                watch.version = Some(version);
                watch.failures = 0;
                watch.next = Some(now + GAP);
                if let Some(details) = details {
                    self.learn_details(device, details);
                }
            }
            Err(error) => {
                watch.failures = watch.failures.saturating_add(1);
                watch.next = Some(now + retry_after(watch.failures));
                tracing::debug!(%error, "another computer did not tell about its sessions");
            }
        }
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

fn retry_after(failures: u32) -> Duration {
    FIRST_RETRY
        .saturating_mul(1_u32 << failures.saturating_sub(1).min(4))
        .min(LAST_RETRY)
}

/// An answer without details says that they did not change since the version that the request
/// named.
fn details_of(answer: Value) -> Result<(u64, Option<Vec<SessionDetail>>)> {
    match EventBody::new(answer) {
        Ok(EventBody::SessionResult {
            details_version: Some(version),
            details,
            ..
        }) if details.as_ref().is_none_or(|details| {
            details.len() <= MAX_SESSIONS && details.iter().all(SessionDetail::is_valid)
        }) =>
        {
            Ok((version, details))
        }
        Ok(EventBody::SessionError { message, .. }) => Err(Error::Text(message)),
        _ => Err(Error::Text(crate::protocol::other_version())),
    }
}
