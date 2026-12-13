use std::{collections::BTreeSet, net::Ipv4Addr, time::Duration};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use kodosi_os::network::{Hardware, Link};
use tokio::{sync::watch, time::Instant};
use uuid::Uuid;

use crate::{
    Command, EventBody,
    network::BackendClient,
    protocol::{WakeDetails, WakeMedium, WakeSetting, WakeSignal, WakeTest},
    text::Text,
};

const BETWEEN_SIGNALS: Duration = Duration::from_secs(10);
pub(crate) const WAKE_WAIT: Duration = Duration::from_secs(90);
const TEST_SLEEP_WAIT: Duration = Duration::from_mins(1);
const TEST_SETTLE: Duration = Duration::from_secs(20);
const TEST_WAKE_WAIT: Duration = Duration::from_mins(2);

pub(crate) fn hardware(text: &str) -> Option<Hardware> {
    let mut hardware = [0; 6];
    let mut parts = text.split(':');
    for byte in &mut hardware {
        let part = parts.next().filter(|part| part.len() == 2)?;
        *byte = u8::from_str_radix(part, 16).ok()?;
    }
    parts.next().is_none().then_some(hardware)
}

#[cfg(feature = "host")]
fn hardware_text(hardware: Hardware) -> String {
    hardware.map(|byte| format!("{byte:02x}")).join(":")
}

#[derive(Clone, Copy)]
struct Place {
    network: u32,
    prefix: u8,
    router: Option<Hardware>,
    public: Option<Ipv4Addr>,
}

impl Place {
    fn of(
        address: Ipv4Addr,
        prefix: u8,
        router: Option<Hardware>,
        public: Option<Ipv4Addr>,
    ) -> Self {
        let mask = u32::MAX
            .checked_shl(32 - u32::from(prefix))
            .unwrap_or_default();
        Self {
            network: address.to_bits() & mask,
            prefix,
            router,
            public,
        }
    }

    fn reaches(&self, other: &Self) -> bool {
        self.prefix == other.prefix
            && self.network == other.network
            && match (self.router, other.router) {
                (Some(own), Some(other)) => own == other,
                // A failed lookup cannot confirm that this is the public
                // address the sleeping computer reported.
                _ => other.public.is_none() || self.public == other.public,
            }
    }
}

fn places(details: &WakeDetails) -> Vec<(Hardware, Place)> {
    let public = details
        .public
        .as_deref()
        .and_then(|public| public.parse().ok());
    details
        .links
        .iter()
        .filter_map(|link| {
            let router = link.router.as_deref().and_then(hardware);
            let place = Place::of(link.address.parse().ok()?, link.prefix, router, public);
            Some((hardware(&link.hardware)?, place))
        })
        .collect()
}

pub(crate) fn helps(helper: &WakeDetails, sleeper: &WakeDetails) -> bool {
    let there = places(sleeper);
    places(helper)
        .iter()
        .any(|(_, here)| there.iter().any(|(_, place)| here.reaches(place)))
}

#[derive(Clone, Default)]
pub(crate) struct OwnNetwork {
    cards: Vec<Link>,
    public: Option<Ipv4Addr>,
    #[cfg(feature = "host")]
    fast_startup: bool,
    #[cfg(feature = "host")]
    standby: bool,
}

impl OwnNetwork {
    pub(crate) async fn read(
        network: &BackendClient,
        public: impl FnOnce(&[Link]) -> bool,
    ) -> Self {
        let read = tokio::task::spawn_blocking(|| Self {
            cards: kodosi_os::network::links(),
            public: None,
            #[cfg(feature = "host")]
            fast_startup: kodosi_os::network::fast_startup(),
            #[cfg(feature = "host")]
            standby: kodosi_os::power::sleeps_with_its_screen(),
        });
        let mut own = read.await.unwrap_or_default();
        if public(&own.cards) {
            own.public = network.public_ipv4().await;
        }
        own
    }

    pub(crate) async fn read_for(network: &BackendClient, sleeper: &WakeDetails) -> Self {
        Self::read(network, |cards| {
            sleeper.public.is_some()
                && (cards.iter().any(|card| card.router.is_none())
                    || sleeper.links.iter().any(|link| link.router.is_none()))
        })
        .await
    }

    fn place(&self, card: &Link) -> Place {
        Place::of(card.address, card.prefix, card.router, self.public)
    }

    pub(crate) fn reaches(&self, sleeper: &WakeDetails) -> bool {
        let there = places(sleeper);
        self.cards.iter().any(|card| {
            let here = self.place(card);
            there.iter().any(|(_, place)| here.reaches(place))
        })
    }

    #[cfg(feature = "host")]
    pub(crate) fn details(
        &self,
        keep_awake: crate::protocol::KeepAwake,
        tested: Option<WakeTest>,
    ) -> WakeDetails {
        use kodosi_os::network::{Medium, Wakes};

        use crate::protocol::{ComputerSystem, WAKE_LINKS_MOST, WakeLink};

        WakeDetails {
            system: ComputerSystem::this(),
            links: self
                .cards
                .iter()
                .filter_map(|card| {
                    Some(WakeLink {
                        hardware: hardware_text(card.hardware?),
                        medium: match card.medium {
                            Medium::Cable => WakeMedium::Cable,
                            Medium::Radio => WakeMedium::Radio,
                        },
                        address: card.address.to_string(),
                        prefix: card.prefix,
                        router: card.router.map(hardware_text),
                        wakes: match card.wakes {
                            Wakes::On => WakeSetting::On,
                            Wakes::Off => WakeSetting::Off,
                            Wakes::Unknown => WakeSetting::Unknown,
                        },
                    })
                })
                .take(WAKE_LINKS_MOST)
                .collect(),
            public: self.public.map(|public| public.to_string()),
            fast_startup: self.fast_startup,
            standby: self.standby,
            keep_awake,
            tested,
        }
    }

    pub(crate) fn signal(&self, sleeper: &WakeDetails) -> WakeSignal {
        let there = places(sleeper);
        let mut outcome = WakeSignal::Elsewhere;
        for card in &self.cards {
            let here = self.place(card);
            let sleepers = there
                .iter()
                .filter(|(_, place)| here.reaches(place))
                .map(|(hardware, _)| *hardware)
                .collect::<Vec<_>>();
            if sleepers.is_empty() {
                continue;
            }
            match kodosi_os::network::wake(card, &sleepers) {
                Ok(()) => outcome = WakeSignal::Sent,
                Err(error) => {
                    tracing::warn!(%error, "the wake signal did not leave this device");
                    if kodosi_os::network::refused_on_local_network(&error)
                        && outcome == WakeSignal::Elsewhere
                    {
                        outcome = WakeSignal::Refused;
                    }
                }
            }
        }
        outcome
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WakeAbility {
    Tested,
    Ready,
    Failed,
    Fix,
    Radio,
    Unknown,
}

impl WakeAbility {
    pub(crate) const fn can_signal(self) -> bool {
        matches!(self, Self::Tested | Self::Ready | Self::Failed)
    }
}

pub(crate) fn ability(details: &WakeDetails, unreported: Option<&WakeTest>) -> WakeAbility {
    let tested = unreported.or(details.tested.as_ref()).filter(|test| {
        details
            .links
            .iter()
            .any(|link| link.hardware == test.hardware && link.wakes != WakeSetting::Off)
    });
    if let Some(test) = tested {
        return if test.woke {
            WakeAbility::Tested
        } else {
            WakeAbility::Failed
        };
    }
    let mut cables = details
        .links
        .iter()
        .filter(|link| link.medium == WakeMedium::Cable)
        .peekable();
    if cables.peek().is_none() {
        return if details.links.is_empty() {
            WakeAbility::Unknown
        } else {
            WakeAbility::Radio
        };
    }
    if cables.any(|link| link.wakes != WakeSetting::Off) {
        WakeAbility::Ready
    } else {
        WakeAbility::Fix
    }
}

pub(crate) fn tested_card(details: &WakeDetails) -> Option<&str> {
    details
        .links
        .iter()
        .filter(|link| link.wakes != WakeSetting::Off)
        .min_by_key(|link| {
            (
                link.medium != WakeMedium::Cable,
                link.wakes != WakeSetting::On,
            )
        })
        .map(|link| link.hardware.as_str())
}

#[derive(Default)]
pub(crate) struct Roused {
    pub(crate) woke: bool,
    pub(crate) signaled: bool,
    pub(crate) refused: Option<String>,
}

pub(crate) enum Tested {
    Refused(Text),
    StayedAwake,
    Recorded(WakeDetails),
    Roused(Roused),
}

// Losing our own connection tells us nothing about whether a computer slept.
#[derive(Default)]
pub(crate) struct Hosts {
    pub(crate) heard: bool,
    pub(crate) online: BTreeSet<String>,
}

impl Hosts {
    pub(crate) fn asleep(&self, device: &str) -> bool {
        self.heard && !self.online.contains(device)
    }
}

pub(crate) struct Rouse {
    pub(crate) network: BackendClient,
    pub(crate) own_device: String,
    pub(crate) sleeper: String,
    pub(crate) details: WakeDetails,
    pub(crate) helpers: Vec<String>,
    pub(crate) hosts: watch::Receiver<Hosts>,
}

impl Rouse {
    pub(crate) async fn wake(self, wait: Duration) -> Roused {
        let Self {
            network,
            own_device,
            sleeper,
            details,
            mut helpers,
            mut hosts,
        } = self;
        let until = Instant::now() + wait;
        let mut roused = Roused::default();
        loop {
            let own = OwnNetwork::read_for(&network, &details).await;
            let here = {
                let details = details.clone();
                tokio::task::spawn_blocking(move || own.signal(&details)).await
            };
            match here {
                Ok(WakeSignal::Sent) => roused.signaled = true,
                Ok(WakeSignal::Refused) => {
                    roused.refused.get_or_insert_with(|| own_device.clone());
                }
                Ok(WakeSignal::Elsewhere) | Err(_) => {}
            }
            let mut asks = helpers
                .iter()
                .map(|helper| ask_signal(network.clone(), helper.clone(), details.clone()))
                .collect::<FuturesUnordered<_>>();
            let mut elsewhere = BTreeSet::new();
            let round = tokio::time::sleep(BETWEEN_SIGNALS);
            tokio::pin!(round);
            loop {
                tokio::select! {
                    awake = hosts.wait_for(|list| list.online.contains(&sleeper)) => {
                        roused.woke = awake.is_ok();
                        return roused;
                    }
                    Some((helper, signal)) = asks.next() => match signal {
                        Some(WakeSignal::Sent) => roused.signaled = true,
                        Some(WakeSignal::Refused) => {
                            roused.refused.get_or_insert(helper);
                        }
                        Some(WakeSignal::Elsewhere) => {
                            elsewhere.insert(helper);
                        }
                        None => {}
                    },
                    () = &mut round => break,
                    () = tokio::time::sleep_until(until) => return roused,
                }
            }
            drop(asks);
            helpers.retain(|helper| !elsewhere.contains(helper));
        }
    }

    pub(crate) async fn test(mut self) -> Tested {
        let asleep = Command::Sleep {
            request_id: Uuid::now_v7().to_string(),
        };
        let answer = match serde_json::to_value(asleep) {
            Ok(request) => self.network.ask_computer(&self.sleeper, request).await,
            Err(error) => return Tested::Refused(Text::plain(error.to_string())),
        };
        match answer.map(serde_json::from_value::<EventBody>) {
            Ok(Ok(EventBody::PowerResult { .. })) => {}
            Ok(Ok(EventBody::PowerError { message, .. })) => return Tested::Refused(message),
            Ok(_) => return Tested::Refused(crate::protocol::other_version()),
            Err(error) => return Tested::Refused(error.text()),
        }
        let gone = self.hosts.wait_for(|list| list.asleep(&self.sleeper));
        if !matches!(tokio::time::timeout(TEST_SLEEP_WAIT, gone).await, Ok(Ok(_))) {
            return Tested::StayedAwake;
        }
        tokio::time::sleep(TEST_SETTLE).await;
        if self.hosts.borrow().online.contains(&self.sleeper) {
            return Tested::StayedAwake;
        }
        let network = self.network.clone();
        let sleeper = self.sleeper.clone();
        let card = tested_card(&self.details).map(str::to_owned);
        let roused = self.wake(TEST_WAKE_WAIT).await;
        let Some(hardware) = card.filter(|_| roused.woke && roused.signaled) else {
            return Tested::Roused(roused);
        };
        let record = serde_json::to_value(Command::RecordWakeTest {
            request_id: Uuid::now_v7().to_string(),
            hardware,
            woke: true,
        });
        let answer = match record {
            Ok(request) => network.ask_computer(&sleeper, request).await.ok(),
            Err(_) => None,
        };
        match answer.map(serde_json::from_value::<EventBody>) {
            Some(Ok(EventBody::PowerResult {
                wake: Some(details),
                ..
            })) if details.validate().is_ok() => Tested::Recorded(details),
            Some(Ok(EventBody::PowerError { message, .. })) => Tested::Refused(message),
            _ => Tested::Roused(roused),
        }
    }
}

async fn ask_signal(
    network: BackendClient,
    helper: String,
    sleeper: WakeDetails,
) -> (String, Option<WakeSignal>) {
    let request = serde_json::to_value(Command::SignalWake {
        request_id: Uuid::now_v7().to_string(),
        sleeper,
    });
    let answer = match request {
        Ok(request) => network.ask_computer(&helper, request).await.ok(),
        Err(_) => None,
    };
    let signal = match answer.map(serde_json::from_value::<EventBody>) {
        Some(Ok(EventBody::PowerResult { signal, .. })) => signal,
        _ => None,
    };
    (helper, signal)
}
