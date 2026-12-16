use std::{io, path::Path, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::{sync::watch, time::Instant};

use super::{Completion, Runtime, saver::Saver};
use crate::{
    Command, Error, Result,
    network::Moment,
    protocol::{KeepAwake, SessionEntry, SessionKind, WakeTest},
};

const AFTER_WORK: Duration = Duration::from_mins(5);
const REASON: &str = "Kodosi keeps this computer awake";
const ANSWER_LEAVES: Duration = Duration::from_secs(1);
const SLEEP_STARTS: Duration = Duration::from_mins(1);
const POWER_CHECK: Duration = Duration::from_mins(1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Awake,
    Plugged,
    Idle,
    Off,
}

type Hold<Held> = Arc<dyn Fn() -> Option<Held> + Send + Sync>;
type OnBattery = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    keep_awake: KeepAwake,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tested: Option<WakeTest>,
}

pub(super) struct Power {
    keep_awake: KeepAwake,
    tested: Option<WakeTest>,
    sleeping: bool,
    slept: bool,
    agents_work: bool,
    dosi_works: bool,
    installs: bool,
    wanted: watch::Sender<Wanted>,
    saver: Saver,
}

impl Power {
    pub(super) fn load(data_root: &Path) -> Self {
        Self::with(
            data_root,
            || {
                kodosi_os::power::Awake::hold(REASON)
                    .inspect_err(|error| {
                        tracing::warn!(%error, "this computer can go to sleep by itself");
                    })
                    .ok()
            },
            kodosi_os::power::on_battery,
        )
    }

    #[cfg(test)]
    pub(super) fn unheld(data_root: &Path) -> Self {
        Self::with(data_root, || None::<()>, || false)
    }

    fn with<Held: Send + 'static>(
        data_root: &Path,
        hold: impl Fn() -> Option<Held> + Send + Sync + 'static,
        on_battery: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        let file = data_root.join("power.json");
        let saved = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .unwrap_or_default();
        let (wanted, changes) = watch::channel(Wanted::Off);
        tokio::spawn(keep(changes, Arc::new(hold), Arc::new(on_battery)));
        let power = Self {
            keep_awake: saved.keep_awake,
            tested: saved.tested,
            sleeping: false,
            slept: false,
            agents_work: false,
            dosi_works: false,
            installs: false,
            wanted,
            saver: Saver::file(file, "the power setting"),
        };
        power.want();
        power
    }

    pub(super) const fn keeps_awake(&self) -> KeepAwake {
        self.keep_awake
    }

    pub(super) fn keep_awake(&mut self, keep_awake: KeepAwake) -> bool {
        if self.keep_awake == keep_awake {
            return false;
        }
        self.keep_awake = keep_awake;
        self.save();
        self.want();
        true
    }

    pub(super) const fn tested(&self) -> Option<&WakeTest> {
        self.tested.as_ref()
    }

    pub(super) fn record_test(&mut self, test: WakeTest) -> bool {
        if test.woke && !self.slept {
            return false;
        }
        self.tested = Some(test);
        self.save();
        true
    }

    fn save(&self) {
        let saved = Saved {
            keep_awake: self.keep_awake,
            tested: self.tested.clone(),
        };
        match serde_json::to_vec(&saved) {
            Ok(bytes) => self.saver.save(bytes),
            Err(error) => tracing::warn!(%error, "could not save the power setting"),
        }
    }

    pub(super) fn agents_work(&mut self, working: bool) {
        self.agents_work = working;
        self.want();
    }

    pub(super) fn dosi_works(&mut self, working: bool) {
        if self.dosi_works != working {
            self.dosi_works = working;
            self.want();
        }
    }

    fn installs(&mut self, installs: bool) {
        if self.installs != installs {
            self.installs = installs;
            self.want();
        }
    }

    pub(super) const fn installing(&self) -> bool {
        self.installs
    }

    fn want(&self) {
        let wanted = match self.keep_awake {
            KeepAwake::Never => Wanted::Off,
            _ if self.agents_work || self.dosi_works || self.installs => Wanted::Awake,
            KeepAwake::Always => Wanted::Plugged,
            KeepAwake::Agents => Wanted::Idle,
        };
        self.wanted
            .send_if_modified(|now| std::mem::replace(now, wanted) != wanted);
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

fn agent_works(entry: &SessionEntry) -> bool {
    entry.kind == SessionKind::Local
        && entry.program.is_some()
        && (entry.working || entry.helpers > 0)
}

impl Runtime {
    pub(super) fn follow_agents(&mut self, entries: &[SessionEntry]) {
        self.power.agents_work(entries.iter().any(agent_works));
    }

    pub(super) fn follow_installs(&mut self) {
        self.power.installs(self.launcher.installs());
    }

    pub(super) fn keep_awake(&mut self, command: &Command, keep_awake: KeepAwake) {
        if self.power.keep_awake(keep_awake) {
            self.publish_power();
        }
        self.result(command);
    }

    pub(super) fn sleep(&mut self, command: &Command) -> Result<()> {
        if self.power.sleeping {
            return Err(Error::Busy);
        }
        self.job_capacity()?;
        let command = command.clone();
        self.spawn(async move {
            let result = tokio::task::spawn_blocking(kodosi_os::power::can_sleep)
                .await
                .map_err(io::Error::other)
                .flatten();
            Completion::SleepChecked { command, result }
        });
        Ok(())
    }

    pub(super) fn sleep_checked(&mut self, command: &Command, result: io::Result<()>) {
        if let Err(error) = result {
            tracing::warn!(%error, "this computer cannot be put to sleep");
            self.error(
                command,
                &Error::Refused(text!(
                    "{computer} does not let Kodosi put it to sleep.",
                    computer = crate::network::host_label()
                )),
            );
            return;
        }
        // Two controllers can both pass can_sleep before either answer arrives.
        // Only one request may pause the network and start a sleep cycle.
        if self.power.sleeping {
            self.error(command, &Error::Busy);
            return;
        }
        self.services.desktop.revoke();
        self.power.sleeping = true;
        self.power.slept = false;
        self.result(command);
        let network = self.network.clone();
        self.spawn(async move {
            tokio::time::sleep(ANSWER_LEAVES).await;
            network.pause().await;
            let before = Moment::now();
            let result = tokio::task::spawn_blocking(kodosi_os::power::sleep)
                .await
                .map_err(io::Error::other)
                .flatten();
            let slept = match &result {
                Ok(kodosi_os::power::Sleep::Starts) => {
                    let until = Instant::now() + SLEEP_STARTS;
                    while Instant::now() < until && !before.slept_until(Moment::now()) {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    before.slept_until(Moment::now())
                }
                Ok(kodosi_os::power::Sleep::Ended) => before.slept_through(Moment::now()),
                Err(_) => false,
            };
            Completion::Slept {
                result: result.map(drop),
                slept,
            }
        });
    }

    pub(super) fn slept(&mut self, result: &io::Result<()>, slept: bool) {
        if let Err(error) = result {
            tracing::warn!(%error, "this computer did not go to sleep");
        }
        self.power.sleeping = false;
        self.power.slept = slept;
        self.network.resume();
        self.retry_views_now();
    }
}

#[derive(Default)]
struct Grace {
    working: bool,
    until: Option<Instant>,
}

impl Grace {
    fn update(&mut self, wanted: Wanted, now: Instant) {
        // The grace period starts when work stops, never when power is
        // disconnected or the user switches away from Always.
        if self.working && wanted != Wanted::Awake {
            self.until = Some(now + AFTER_WORK);
        }
        self.working = wanted == Wanted::Awake;
        if matches!(wanted, Wanted::Off | Wanted::Awake) || self.until.is_some_and(|at| at <= now) {
            self.until = None;
        }
    }
}

async fn keep<Held: Send + 'static>(
    mut wanted: watch::Receiver<Wanted>,
    hold: Hold<Held>,
    on_battery: OnBattery,
) {
    let mut awake = None;
    let mut grace = Grace::default();
    loop {
        let now = *wanted.borrow_and_update();
        grace.update(now, Instant::now());
        let keeps = match now {
            Wanted::Awake => true,
            Wanted::Plugged => !runs_on_battery(&on_battery).await,
            Wanted::Idle | Wanted::Off => false,
        };
        if keeps && awake.is_none() {
            let hold = Arc::clone(&hold);
            awake = tokio::task::spawn_blocking(move || hold())
                .await
                .ok()
                .flatten();
        } else if !keeps && grace.until.is_none() {
            release(&mut awake).await;
        }
        // A transient OS failure must not leave the rest of a long job
        // unprotected. A successful hold needs no polling while work runs.
        let check = (now == Wanted::Plugged || (keeps && awake.is_none()))
            .then(|| Instant::now() + POWER_CHECK);
        let next = grace.until.into_iter().chain(check).min();
        tokio::select! {
            changed = wanted.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            () = wait_until(next) => {}
        }
    }
    release(&mut awake).await;
}

async fn runs_on_battery(on_battery: &OnBattery) -> bool {
    let on_battery = Arc::clone(on_battery);
    tokio::task::spawn_blocking(move || on_battery())
        .await
        .unwrap_or(false)
}

async fn wait_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

async fn release<Held: Send + 'static>(awake: &mut Option<Held>) {
    if let Some(awake) = awake.take() {
        drop(tokio::task::spawn_blocking(move || drop(awake)).await);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grace_only_follows_work_and_explicit_off_cancels_it() {
        let mut grace = Grace::default();
        let now = Instant::now();
        grace.update(Wanted::Plugged, now);
        grace.update(Wanted::Idle, now);
        assert!(grace.until.is_none());
        grace.update(Wanted::Awake, now);
        grace.update(Wanted::Plugged, now);
        grace.update(Wanted::Idle, now + POWER_CHECK);
        assert_eq!(grace.until, Some(now + AFTER_WORK));
        grace.update(Wanted::Idle, now + AFTER_WORK);
        assert!(grace.until.is_none());
        grace.update(Wanted::Awake, now);
        grace.update(Wanted::Idle, now);
        grace.update(Wanted::Off, now);
        assert!(grace.until.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_hold_is_retried_and_released_on_shutdown() {
        let (wanted, changes) = watch::channel(Wanted::Awake);
        let (held, mut events) = tokio::sync::mpsc::unbounded_channel();
        let attempts = std::sync::atomic::AtomicUsize::new(0);
        let worker = tokio::spawn(keep(
            changes,
            Arc::new(move || {
                let count = attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                held.send(count).unwrap();
                (count > 0).then(|| held.clone())
            }),
            Arc::new(|| false),
        ));
        assert_eq!(events.recv().await, Some(0));
        let retry = Instant::now();
        assert_eq!(events.recv().await, Some(1));
        assert!(retry.elapsed() >= POWER_CHECK);
        drop(wanted);
        worker.await.unwrap();
        assert_eq!(events.recv().await, None);
    }
}
