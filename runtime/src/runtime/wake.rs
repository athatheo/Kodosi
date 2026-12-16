use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{sync::watch, time::Instant};
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use super::{Completion, MAX_JOBS, Runtime, saver::Saver};
use crate::{
    Command, Error, EventBody, Result,
    protocol::{
        Away, ComputerPower, ComputerSystem, KeepAwake, PowerBusy, WakeDetails, WakeProof, WakeTest,
    },
    text::Text,
    wake::{self, Hosts, OwnNetwork, Rouse, Roused, Tested, WakeAbility},
};

const MOST_BYTES: usize = 1024 * 1024;
const REFRESH: Duration = Duration::from_mins(10);
const RETRY: Duration = Duration::from_mins(2);

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Known {
    details: WakeDetails,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unreported: Option<WakeTest>,
}

impl Known {
    // When either side cannot identify its router, compare the two
    // public addresses before trusting a matching private subnet.
    fn needs_public_address(&self) -> bool {
        self.details.public.is_some() && self.details.links.iter().any(|link| link.router.is_none())
    }
}

#[derive(Default)]
struct Ask {
    asking: Option<u64>,
    next: Option<Instant>,
}

struct FailedWake {
    message: Text,
    local_network_refused: bool,
}

impl FailedWake {
    const fn text(message: Text) -> Self {
        Self {
            message,
            local_network_refused: false,
        }
    }
}

struct Attempt {
    kind: PowerBusy,
    _cancel: DropGuard,
}

pub(super) struct Wakes {
    accounts: BTreeMap<String, BTreeMap<String, Known>>,
    saver: Saver,
    asks: HashMap<String, Ask>,
    asked: u64,
    hosts: watch::Sender<Hosts>,
    busy: HashMap<String, Attempt>,
    failed: HashMap<String, FailedWake>,
    own: OwnNetwork,
    own_read: Option<u64>,
    reading_own: Option<u64>,
    refresh_own: Option<Instant>,
    published: Option<Value>,
}

impl Wakes {
    pub(super) fn load(data_root: &Path) -> Self {
        let file = data_root.join("network").join("wake.json");
        let accounts = std::fs::read(&file)
            .ok()
            .filter(|bytes| bytes.len() <= MOST_BYTES)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            accounts,
            saver: Saver::file(file, "how the computers wake"),
            asks: HashMap::new(),
            asked: 0,
            hosts: watch::Sender::new(Hosts::default()),
            busy: HashMap::new(),
            failed: HashMap::new(),
            own: OwnNetwork::default(),
            own_read: None,
            reading_own: None,
            refresh_own: None,
            published: None,
        }
    }

    fn save(&self) {
        match serde_json::to_vec(&self.accounts) {
            Ok(bytes) => self.saver.save(bytes),
            Err(error) => tracing::warn!(%error, "could not save how the computers wake"),
        }
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }

    pub(super) fn network_changed(&mut self) {
        self.own_read = None;
        self.reading_own = None;
        self.refresh_own = None;
    }

    pub(super) fn forget_account(&mut self) {
        self.asks.clear();
        self.network_changed();
        self.hosts.send_replace(Hosts::default());
        self.busy.clear();
        self.failed.clear();
        self.published = None;
    }

    fn is_online(&self, device: &str) -> bool {
        self.hosts.borrow().online.contains(device)
    }
}

#[cfg(feature = "host")]
fn result_with(command: &Command, name: &str, value: impl Serialize) -> Value {
    json!({"type":"power.result", "requestId":command.request_id(),
        "operation":command.operation(), name:value})
}

fn details_of(answer: Value) -> Result<WakeDetails> {
    match serde_json::from_value(answer) {
        Ok(EventBody::PowerResult {
            wake: Some(details),
            ..
        }) => {
            details.validate()?;
            Ok(details)
        }
        Ok(EventBody::PowerError { message, .. }) => Err(Error::Refused(message)),
        _ => Err(Error::Text(crate::protocol::other_version())),
    }
}

fn expectation(ability: WakeAbility) -> Option<Text> {
    Some(match ability {
        WakeAbility::Tested | WakeAbility::Ready => text!("Kodosi can wake it."),
        WakeAbility::Failed => cannot_wake(),
        WakeAbility::Radio => text!("Kodosi cannot wake it over Wi-Fi."),
        WakeAbility::Fix => text!("Kodosi cannot wake it. Turn on Wake-on-LAN on it."),
        WakeAbility::Unknown => return None,
    })
}

const fn sign(ability: WakeAbility, can_test: bool) -> Option<WakeProof> {
    match ability {
        WakeAbility::Tested => Some(WakeProof::Tested),
        WakeAbility::Ready if can_test => Some(WakeProof::Untested),
        WakeAbility::Failed | WakeAbility::Radio | WakeAbility::Fix => Some(WakeProof::Blocked),
        WakeAbility::Ready | WakeAbility::Unknown => None,
    }
}

const fn away(online: bool, can_wake: bool, busy: Option<PowerBusy>) -> Option<Away> {
    if online {
        None
    } else if can_wake || matches!(busy, Some(PowerBusy::Waking)) {
        Some(Away::Asleep)
    } else {
        Some(Away::Offline)
    }
}

fn sleep_warning(ability: WakeAbility, nobody: bool) -> Option<Text> {
    match ability {
        WakeAbility::Tested | WakeAbility::Ready => nobody.then(nobody_there),
        WakeAbility::Failed | WakeAbility::Radio | WakeAbility::Fix | WakeAbility::Unknown => {
            Some(cannot_wake())
        }
    }
}

fn did_not_wake(roused: &Roused, details: &WakeDetails, helper: Option<&str>) -> Text {
    if roused.signaled {
        let firmware = match details.system {
            ComputerSystem::Mac => false,
            ComputerSystem::Windows => !details.fast_startup,
            ComputerSystem::Linux => true,
        };
        if firmware {
            text!("It did not wake. Turn on Wake-on-LAN in its BIOS.")
        } else {
            text!("It did not wake.")
        }
    } else if let Some(helper) = helper {
        text!(
            "It did not wake. Kodosi on {helper} cannot use the local network.",
            helper = helper
        )
    } else {
        nobody_there()
    }
}

fn cannot_wake() -> Text {
    text!("Kodosi cannot wake it.")
}

fn did_not_stay_asleep() -> Text {
    text!("It did not stay asleep.")
}

fn nobody_there() -> Text {
    text!("Kodosi cannot wake it from outside its network.")
}

impl Runtime {
    pub(super) fn power_event(&self) -> Value {
        #[cfg_attr(
            not(feature = "host"),
            expect(unused_mut, reason = "a viewer has no setting")
        )]
        let mut event = json!({"type":"power.state", "computers":self.computers()});
        #[cfg(feature = "host")]
        {
            event["keepAwake"] = json!(self.power.keeps_awake());
        }
        event
    }

    pub(super) fn publish_power(&mut self) {
        let event = self.power_event();
        if self.wakes.published.as_ref() != Some(&event) {
            self.wakes.published = Some(event.clone());
            self.emit(event);
        }
    }

    fn device_labels(&self) -> BTreeMap<String, String> {
        self.cached_events
            .get("devices.list")
            .and_then(|list| list["devices"].as_array())
            .into_iter()
            .flatten()
            .filter(|device| device["recoveryKey"] != true)
            .filter_map(|device| {
                Some((
                    device["deviceId"].as_str()?.to_owned(),
                    device["label"].as_str()?.to_owned(),
                ))
            })
            .collect()
    }

    fn known(&self, device: &str) -> Option<&Known> {
        self.wakes
            .accounts
            .get(self.scope.user.as_ref()?)?
            .get(device)
    }

    fn sender_for(&self, sleeper: &str, details: &WakeDetails) -> bool {
        if self.wakes.own.reaches(details) {
            return true;
        }
        let hosts = self.wakes.hosts.borrow();
        let Some(known) = self
            .scope
            .user
            .as_ref()
            .and_then(|user| self.wakes.accounts.get(user))
        else {
            return false;
        };
        hosts
            .online
            .iter()
            .filter(|helper| *helper != sleeper)
            .filter_map(|helper| known.get(helper))
            .any(|helper| wake::helps(&helper.details, details))
    }

    fn wake_connected(&self) -> bool {
        let link = &self.network.inner.link;
        self.online
            && self.wakes.hosts.borrow().heard
            && link.down_since().is_none()
            && self.wakes.own_read == Some(link.connects())
    }

    fn computers(&self) -> Vec<ComputerPower> {
        let Some(identity) = self.network.identity().filter(|identity| identity.enrolled) else {
            return Vec::new();
        };
        let labels = self.device_labels();
        let connected = self.wake_connected();
        let mut computers = Vec::new();
        #[cfg(feature = "host")]
        if self.wakes.own_read.is_some() {
            let details = self
                .wakes
                .own
                .details(self.power.keeps_awake(), self.power.tested().cloned());
            let ability = wake::ability(&details, None);
            computers.push(ComputerPower {
                device_id: identity.device_id.clone(),
                system: ComputerSystem::this(),
                away: None,
                wakes: sign(ability, false),
                note: expectation(ability),
                problem: None,
                local_network_refused: false,
                sleep_warning: None,
                can_wake: false,
                can_test: false,
                busy: None,
                keep_awake: details.keep_awake,
            });
        }
        let known = self
            .scope
            .user
            .as_ref()
            .and_then(|user| self.wakes.accounts.get(user));
        for (device, known) in known.into_iter().flatten() {
            if !labels.contains_key(device) || *device == identity.device_id {
                continue;
            }
            let online = self.online && self.wakes.is_online(device);
            let ability = wake::ability(&known.details, known.unreported.as_ref());
            let busy = self.wakes.busy.get(device).map(|attempt| attempt.kind);
            let usable = ability.can_signal();
            let sender = usable && connected && self.sender_for(device, &known.details);
            let failed = self.wakes.failed.get(device);
            let problem = failed
                .map(|failed| failed.message.clone())
                .or_else(|| (usable && connected && !online && !sender).then(nobody_there));
            let local_network_refused = failed.is_some_and(|failed| failed.local_network_refused);
            let sleep_warning = if online {
                sleep_warning(ability, !sender)
            } else {
                None
            };
            let can_wake = sender && !online && busy.is_none();
            let can_test = sender && online && busy.is_none() && !known.details.standby;
            computers.push(ComputerPower {
                device_id: device.clone(),
                system: known.details.system,
                away: away(online, can_wake, busy),
                wakes: sign(ability, can_test),
                note: expectation(ability),
                problem,
                local_network_refused,
                sleep_warning,
                can_wake,
                can_test,
                busy,
                keep_awake: known.details.keep_awake,
            });
        }
        computers
    }

    pub(super) fn hosts_heard(&mut self, ids: &Value) {
        let hosts = Hosts {
            heard: ids.is_array(),
            online: ids
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        };
        let event = json!({"type":"devices.hosts", "deviceIds":hosts.online});
        self.cached_events
            .insert("devices.hosts".to_owned(), event.clone());
        let before = self.wakes.hosts.send_replace(hosts);
        #[cfg(feature = "host")]
        self.desktop_computers();
        for device in before
            .online
            .symmetric_difference(&self.wakes.hosts.borrow().online)
        {
            self.wakes.asks.remove(device);
            self.wakes.failed.remove(device);
        }
        self.ask_wakes();
        self.publish_power();
        self.emit(event);
    }

    pub(super) fn devices_listed(&mut self) {
        #[cfg(feature = "host")]
        self.desktop_computers();
        if self
            .cached_events
            .get("devices.list")
            .is_some_and(|list| list["localDeviceEnrolled"] == true)
        {
            let labels = self.device_labels();
            self.wakes
                .asks
                .retain(|device, _| labels.contains_key(device));
            self.wakes
                .busy
                .retain(|device, _| labels.contains_key(device));
            self.wakes
                .failed
                .retain(|device, _| labels.contains_key(device));
            if let Some(user) = &self.scope.user
                && let Some(known) = self.wakes.accounts.get_mut(user)
                && known.keys().any(|device| !labels.contains_key(device))
            {
                known.retain(|device, _| labels.contains_key(device));
                self.wakes.save();
            }
        }
        self.ask_wakes();
        self.publish_power();
    }

    #[cfg(feature = "host")]
    fn desktop_computers(&self) {
        let online = self.wakes.hosts.borrow();
        let labels = self.device_labels();
        self.services.desktop.computers(&labels, &online.online);
    }

    pub(super) fn ask_wakes(&mut self) {
        let Some(identity) = self.network.identity().filter(|identity| identity.enrolled) else {
            return;
        };
        self.read_own();
        let online = self.wakes.hosts.borrow().online.clone();
        if online.is_empty() {
            return;
        }
        let labels = self.device_labels();
        let now = Instant::now();
        let mut room = MAX_JOBS.saturating_sub(self.jobs.len());
        for device in online {
            if !labels.contains_key(&device) {
                continue;
            }
            let unreported = self
                .known(&device)
                .and_then(|known| known.unreported.clone());
            let ask = self.wakes.asks.entry(device.clone()).or_default();
            if room == 0
                || device == identity.device_id
                || ask.asking.is_some()
                || ask.next.is_some_and(|next| next > now)
            {
                continue;
            }
            let request_id = Uuid::now_v7().to_string();
            let command = match unreported.clone() {
                Some(WakeTest { hardware, woke }) => Command::RecordWakeTest {
                    request_id,
                    hardware,
                    woke,
                },
                None => Command::DescribeWake { request_id },
            };
            let Ok(request) = serde_json::to_value(command) else {
                continue;
            };
            self.wakes.asked += 1;
            let number = self.wakes.asked;
            ask.asking = Some(number);
            room -= 1;
            let network = self.network.clone();
            self.spawn(async move {
                let result = network
                    .ask_computer(&device, request)
                    .await
                    .map_err(Error::from)
                    .and_then(details_of);
                Completion::WakeDescribed {
                    device,
                    number,
                    reported: unreported,
                    result,
                }
            });
        }
    }

    pub(super) fn wake_described(
        &mut self,
        device: String,
        number: u64,
        reported: Option<&WakeTest>,
        result: Result<WakeDetails>,
    ) {
        let Some(user) = self.scope.user.clone() else {
            return;
        };
        let now = Instant::now();
        let Some(ask) = self
            .wakes
            .asks
            .get_mut(&device)
            .filter(|ask| ask.asking == Some(number))
        else {
            return;
        };
        ask.asking = None;
        match result {
            Ok(details) => {
                ask.next = Some(now + REFRESH);
                let known = self.wakes.accounts.entry(user).or_default();
                let unreported = known
                    .get(&device)
                    .and_then(|known| known.unreported.clone())
                    .filter(|unreported| Some(unreported) != reported);
                let fresh = Known {
                    details,
                    unreported,
                };
                let changed = known.get(&device).is_none_or(|known| {
                    known.details != fresh.details || known.unreported != fresh.unreported
                });
                if changed {
                    let first_missing_router = fresh.needs_public_address()
                        && !known.values().any(Known::needs_public_address);
                    known.insert(device, fresh);
                    if first_missing_router {
                        self.wakes.network_changed();
                        self.read_own();
                    }
                    self.wakes.save();
                    self.publish_power();
                }
            }
            Err(error) => {
                ask.next = Some(now + RETRY);
                tracing::debug!(%error, "a computer did not say how it wakes");
                if let Error::Refused(reason) = error
                    && let Some(reported) = reported.filter(|reported| reported.woke)
                    && let Some(known) = self
                        .wakes
                        .accounts
                        .get_mut(&user)
                        .and_then(|known| known.get_mut(&device))
                    && known.unreported.as_ref() == Some(reported)
                {
                    known.unreported = None;
                    self.wakes.failed.insert(device, FailedWake::text(reason));
                    self.wakes.save();
                    self.publish_power();
                }
            }
        }
    }

    fn read_own(&mut self) {
        let connects = self.network.inner.link.connects();
        if !self.online
            || self.wakes.reading_own.is_some()
            || (self.wakes.own_read == Some(connects)
                && self
                    .wakes
                    .refresh_own
                    .is_some_and(|next| next > Instant::now()))
            || self.jobs.len() >= MAX_JOBS
        {
            return;
        }
        let missing_router = self
            .scope
            .user
            .as_ref()
            .and_then(|user| self.wakes.accounts.get(user))
            .is_some_and(|known| known.values().any(Known::needs_public_address));
        self.wakes.asked += 1;
        let number = self.wakes.asked;
        self.wakes.reading_own = Some(number);
        let network = self.network.clone();
        self.spawn(async move {
            Completion::OwnNetwork {
                own: OwnNetwork::read(&network, |cards| {
                    !cards.is_empty()
                        && (missing_router || cards.iter().any(|card| card.router.is_none()))
                })
                .await,
                connects,
                number,
            }
        });
    }

    pub(super) fn own_network_read(&mut self, own: OwnNetwork, connects: u64, number: u64) {
        if self.wakes.reading_own != Some(number) {
            return;
        }
        self.wakes.reading_own = None;
        if connects != self.network.inner.link.connects() {
            self.read_own();
            return;
        }
        self.wakes.own_read = Some(connects);
        self.wakes.refresh_own = Some(Instant::now() + REFRESH);
        self.wakes.own = own;
        self.publish_power();
    }

    pub(super) fn start_wake(
        &mut self,
        command: &Command,
        device: &str,
        kind: PowerBusy,
    ) -> Result<()> {
        let rouse = self.rouse(device, kind == PowerBusy::Testing)?;
        self.result(command);
        let lifetime = CancellationToken::new();
        self.wakes.busy.insert(
            device.to_owned(),
            Attempt {
                kind,
                _cancel: lifetime.clone().drop_guard(),
            },
        );
        self.wakes.failed.remove(device);
        self.publish_power();
        let device = device.to_owned();
        self.spawn(async move {
            let details = rouse.details.clone();
            let result = lifetime
                .run_until_cancelled(async move {
                    match kind {
                        PowerBusy::Waking => Tested::Roused(rouse.wake(wake::WAKE_WAIT).await),
                        PowerBusy::Testing => rouse.test().await,
                    }
                })
                .await;
            Completion::WakeFinished {
                device,
                details,
                lifetime,
                result,
            }
        });
        Ok(())
    }

    fn rouse(&self, device: &str, awake: bool) -> Result<Rouse> {
        self.job_capacity()?;
        let identity = self
            .network
            .identity()
            .filter(|identity| identity.enrolled)
            .ok_or_else(|| Error::Refused(text!("This device is not approved.")))?;
        let computer = self.device_labels().remove(device).ok_or_else(|| {
            Error::Refused(text!("That computer is not an approved device of yours."))
        })?;
        let Some(known) = self.known(device) else {
            return Err(Error::Refused(text!(
                "Kodosi cannot wake {computer} yet. Open Kodosi on it one time.",
                computer = computer
            )));
        };
        if self.wakes.busy.contains_key(device) {
            return Err(Error::Busy);
        }
        if awake
            && (known.details.standby
                || !wake::ability(&known.details, known.unreported.as_ref()).can_signal())
        {
            return Err(Error::Refused(text!(
                "Kodosi cannot check that {computer} wakes.",
                computer = computer
            )));
        }
        if !self.wake_connected() {
            return Err(Error::Refused(text!(
                "Kodosi could not reach the connection service."
            )));
        }
        if self.wakes.is_online(device) != awake {
            return Err(Error::Refused(if awake {
                text!("{computer} is not online.", computer = computer)
            } else {
                text!("{computer} is awake.", computer = computer)
            }));
        }
        if !self.sender_for(device, &known.details) {
            return Err(Error::Refused(nobody_there()));
        }
        let helpers = self
            .wakes
            .hosts
            .borrow()
            .online
            .iter()
            .filter(|helper| *helper != device && **helper != identity.device_id)
            .cloned()
            .collect();
        Ok(Rouse {
            network: self.network.clone(),
            own_device: identity.device_id,
            sleeper: device.to_owned(),
            details: known.details.clone(),
            helpers,
            hosts: self.wakes.hosts.subscribe(),
        })
    }

    pub(super) fn kept_awake(&mut self, device: &str, keep_awake: KeepAwake) {
        let Some(user) = self.scope.user.clone() else {
            return;
        };
        let Some(known) = self
            .wakes
            .accounts
            .get_mut(&user)
            .and_then(|known| known.get_mut(device))
        else {
            return;
        };
        // A description already in flight can still contain the old choice.
        // Its number must no longer match when it comes back.
        self.wakes.asks.remove(device);
        known.details.keep_awake = keep_awake;
        self.wakes.save();
        self.publish_power();
    }

    fn roused(&mut self, device: &str, details: &WakeDetails, roused: &Roused) {
        let labels = self.device_labels();
        if !roused.woke && !self.wakes.is_online(device) && labels.contains_key(device) {
            let helper = roused
                .refused
                .as_ref()
                .and_then(|helper| labels.get(helper));
            let own_device = self.network.identity().map(|identity| identity.device_id);
            let local_network_refused =
                !roused.signaled && roused.refused.is_some() && roused.refused == own_device;
            let message = if local_network_refused {
                text!("It did not wake. Kodosi cannot use the local network on this device.")
            } else {
                did_not_wake(roused, details, helper.map(String::as_str))
            };
            self.wakes.failed.insert(
                device.to_owned(),
                FailedWake {
                    message,
                    local_network_refused,
                },
            );
        }
        self.publish_power();
    }

    pub(super) fn wake_finished(&mut self, device: &str, details: &WakeDetails, tested: Tested) {
        let Some(attempt) = self.wakes.busy.remove(device) else {
            return;
        };
        if attempt.kind == PowerBusy::Waking
            && let Tested::Roused(roused) = &tested
        {
            self.roused(device, details, roused);
            return;
        }
        let roused = match tested {
            Tested::Roused(roused) => roused,
            Tested::Refused(reason) => {
                self.wakes
                    .failed
                    .insert(device.to_owned(), FailedWake::text(reason));
                self.publish_power();
                return;
            }
            Tested::StayedAwake => {
                if self.device_labels().contains_key(device) {
                    self.wakes
                        .failed
                        .insert(device.to_owned(), FailedWake::text(did_not_stay_asleep()));
                }
                self.publish_power();
                return;
            }
            Tested::Recorded(fresh) => {
                self.wakes.asks.remove(device);
                if let Some(user) = self.scope.user.clone() {
                    let known = Known {
                        details: fresh,
                        unreported: None,
                    };
                    self.wakes
                        .accounts
                        .entry(user)
                        .or_default()
                        .insert(device.to_owned(), known);
                    self.wakes.save();
                }
                self.publish_power();
                return;
            }
        };
        if roused.woke && !roused.signaled && self.device_labels().contains_key(device) {
            self.wakes
                .failed
                .insert(device.to_owned(), FailedWake::text(did_not_stay_asleep()));
        }
        if roused.signaled
            && let Some(user) = self.scope.user.clone()
            && let Some(hardware) = wake::tested_card(details)
            && let Some(known) = self
                .wakes
                .accounts
                .get_mut(&user)
                .and_then(|known| known.get_mut(device))
        {
            known.unreported = Some(WakeTest {
                hardware: hardware.to_owned(),
                woke: roused.woke,
            });
            self.wakes.save();
        }
        self.roused(device, details, &roused);
        self.wakes.asks.remove(device);
        self.ask_wakes();
    }
}

#[cfg(feature = "host")]
impl Runtime {
    pub(super) fn describe_wake(&mut self, command: &Command) -> Result<()> {
        self.job_capacity()?;
        let network = self.network.clone();
        let command = command.clone();
        self.spawn(async move {
            Completion::WakeRead {
                command,
                own: OwnNetwork::read(&network, |_| true).await,
            }
        });
        Ok(())
    }

    pub(super) fn record_wake_test(&mut self, command: &Command, test: WakeTest) -> Result<()> {
        self.job_capacity()?;
        if !self.power.record_test(test) {
            return Err(Error::Refused(did_not_stay_asleep()));
        }
        self.describe_wake(command)
    }

    pub(super) fn wake_read(&mut self, command: &Command, own: OwnNetwork) {
        let details = own.details(self.power.keeps_awake(), self.power.tested().cloned());
        self.emit(result_with(command, "wake", details));
    }

    pub(super) fn signal_wake(&mut self, command: &Command, sleeper: &WakeDetails) -> Result<()> {
        self.job_capacity()?;
        let network = self.network.clone();
        let command = command.clone();
        let sleeper = sleeper.clone();
        self.spawn(async move {
            let own = OwnNetwork::read_for(&network, &sleeper).await;
            let signal = tokio::task::spawn_blocking(move || own.signal(&sleeper))
                .await
                .map_err(|error| Error::Text(Text::plain(error.to_string())));
            Completion::WakeSignaled { command, signal }
        });
        Ok(())
    }

    pub(super) fn wake_signaled(
        &self,
        command: &Command,
        signal: Result<crate::protocol::WakeSignal>,
    ) {
        match signal {
            Ok(signal) => self.emit(result_with(command, "signal", signal)),
            Err(error) => self.error(command, &error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::tests::{registry_fixture, sign_in};

    fn computers() -> (Runtime, tempfile::TempDir) {
        let (mut runtime, root) = registry_fixture();
        sign_in(&mut runtime, true);
        runtime.wakes.own_read = Some(runtime.network.inner.link.connects());
        let mut devices = Vec::new();
        for (id, octet) in [("desk", 1), ("helper", 2)] {
            devices.push(json!({"deviceId":id,"label":id}));
            let details = serde_json::from_value(json!({
                "system":"mac", "links":[{"hardware":format!("02:00:00:00:00:{octet:02}"),
                "medium":"cable","address":format!("192.0.2.{octet}"),"prefix":24,"wakes":"on"}]
            }))
            .unwrap();
            runtime
                .wakes
                .accounts
                .entry("owner".into())
                .or_default()
                .insert(
                    id.into(),
                    Known {
                        details,
                        unreported: None,
                    },
                );
        }
        runtime.cached_events.insert(
            "devices.list".into(),
            json!({"localDeviceEnrolled":true,"devices":devices}),
        );
        runtime.hosts_heard(&json!(["helper"]));
        (runtime, root)
    }

    #[tokio::test]
    async fn a_lost_connection_is_not_evidence_of_sleep() {
        let (mut runtime, _root) = computers();
        let update = |runtime: &mut Runtime, ids: Value| {
            runtime.network_event(crate::network::BackendEvent {
                generation: runtime.network.generation(),
                user_id: Some("owner".into()),
                event: json!({"type":"network.hosts","deviceIds":ids}),
            })
        };
        update(&mut runtime, json!(["desk", "helper"]));
        assert!(runtime.rouse("desk", true).is_ok());
        update(&mut runtime, Value::Null);
        assert!(!runtime.wakes.hosts.borrow().asleep("desk"));
        assert_eq!(
            runtime.cached_events["devices.hosts"]["deviceIds"],
            json!([])
        );
        assert!(!runtime.wake_connected());
        assert!(runtime.rouse("desk", false).is_err());
        assert!(
            runtime
                .computers()
                .iter()
                .all(|computer| !computer.can_wake && !computer.can_test)
        );
        update(&mut runtime, json!([]));
        assert!(runtime.wakes.hosts.borrow().asleep("desk"));
        update(&mut runtime, json!(["helper"]));
        assert!(runtime.rouse("desk", false).is_ok());
    }

    #[tokio::test]
    async fn a_shared_subnet_alone_cannot_confirm_a_known_public_address() {
        let (mut runtime, _root) = computers();
        let public = "198.51.100.14".to_owned();
        let report = |runtime: &mut Runtime, device: &str| {
            runtime
                .wakes
                .accounts
                .get_mut("owner")
                .unwrap()
                .get_mut(device)
                .unwrap()
                .details
                .public = Some(public.clone());
        };
        report(&mut runtime, "desk");
        assert!(runtime.rouse("desk", false).is_err());
        runtime.hosts_heard(&json!(["desk", "helper"]));
        let warning = |runtime: &Runtime| {
            runtime
                .computers()
                .into_iter()
                .find(|power| power.device_id == "desk")
                .unwrap()
                .sleep_warning
        };
        assert!(warning(&runtime).is_some());
        report(&mut runtime, "helper");
        assert!(warning(&runtime).is_none());
        runtime.hosts_heard(&json!(["helper"]));
        assert!(runtime.rouse("desk", false).is_ok());
    }

    #[tokio::test]
    async fn losing_approval_cancels_pending_signals_before_the_worker_starts() {
        for removed in [true, false] {
            let (mut runtime, _root) = computers();
            runtime.jobs.shutdown().await;
            let command = Command::Wake {
                device_id: "desk".into(),
                request_id: Uuid::now_v7().to_string(),
            };
            runtime
                .start_wake(&command, "desk", PowerBusy::Waking)
                .unwrap();
            if removed {
                runtime.cached_events.get_mut("devices.list").unwrap()["devices"] = json!([]);
                runtime.devices_listed();
                assert!(runtime.known("desk").is_none());
            } else {
                runtime.wakes.forget_account();
            }
            let job = runtime.jobs.join_next().await.unwrap().unwrap();
            assert!(matches!(
                job.completion,
                Completion::WakeFinished { result: None, .. }
            ));
            assert!(runtime.wakes.busy.is_empty());
        }
    }

    #[tokio::test]
    async fn a_stale_check_cannot_put_a_computer_to_sleep_with_wake_disabled() {
        let (mut runtime, _root) = computers();
        runtime.hosts_heard(&json!(["desk", "helper"]));
        assert!(runtime.rouse("desk", true).is_ok());
        let computer = runtime
            .wakes
            .accounts
            .get_mut("owner")
            .unwrap()
            .get_mut("desk")
            .unwrap();
        computer.details.tested = Some(WakeTest {
            hardware: computer.details.links[0].hardware.clone(),
            woke: true,
        });
        computer.details.links[0].wakes = crate::protocol::WakeSetting::Off;
        assert!(wake::tested_card(&computer.details).is_none());
        assert!(runtime.rouse("desk", true).is_err());
        let power = runtime
            .computers()
            .into_iter()
            .find(|power| power.device_id == "desk")
            .unwrap();
        assert!(!power.can_test);
        assert!(power.sleep_warning.is_some());
    }
}
