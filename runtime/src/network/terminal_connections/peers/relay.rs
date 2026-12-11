use std::{collections::HashMap, net::SocketAddr, time::SystemTime};

use aws_lc_rs::hmac;
use serde_json::Value;
use uuid::Uuid;

use super::*;

pub(super) const DATA: u8 = 0x10;
const BIND: u8 = 0x11;
pub(super) const BOUND: u8 = 0x12;
const ALLOCATION: usize = 7;
const HEADER: usize = 1 + ALLOCATION;
const SECRET: usize = 32;
const MAC: usize = 16;
const BIND_BYTES: usize = HEADER + 1 + 8 + MAC;
const REBIND: Duration = Duration::from_secs(1);
const QUICK_BINDS: u32 = 5;
const KEEP_BOUND: Duration = Duration::from_secs(15);
const STAND_IN_V6: [u16; 4] = [0xfd6b, 0x6f64, 0x6f73, 0x6900];
const STAND_IN_V4: u8 = 240;
const STAND_IN_PORT: u16 = 3478;

#[derive(Clone, Debug)]
pub(crate) struct Grant {
    allocation: [u8; ALLOCATION],
    slot: u8,
    secret: [u8; SECRET],
    server_time: i64,
    given: SystemTime,
}

impl Grant {
    pub(crate) fn read(value: &Value) -> Result<(Uuid, Self)> {
        let pipe = wire::id(value, "pipe")?;
        let allocation = wire::decode_b64(value, "allocation", ALLOCATION)?
            .try_into()
            .map_err(|_| invalid("Invalid relay allocation."))?;
        let secret = wire::decode_b64(value, "secret", SECRET)?
            .try_into()
            .map_err(|_| invalid("Invalid relay secret."))?;
        let slot = value
            .get("slot")
            .and_then(Value::as_u64)
            .filter(|slot| *slot <= 1)
            .and_then(|slot| u8::try_from(slot).ok())
            .ok_or_else(|| invalid("Invalid relay slot."))?;
        let server_time = value
            .get("now")
            .and_then(Value::as_i64)
            .ok_or_else(|| invalid("Invalid relay time."))?;
        Ok((
            pipe,
            Self {
                allocation,
                slot,
                secret,
                server_time,
                given: SystemTime::now(),
            },
        ))
    }

    fn bind(&self) -> [u8; BIND_BYTES] {
        let since = self
            .given
            .elapsed()
            .ok()
            .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
            .unwrap_or(0);
        self.bind_at(self.server_time.saturating_add(since))
    }

    fn bind_at(&self, time: i64) -> [u8; BIND_BYTES] {
        let mut packet = [0; BIND_BYTES];
        packet[0] = BIND;
        packet[1..HEADER].copy_from_slice(&self.allocation);
        packet[HEADER] = self.slot;
        packet[HEADER + 1..HEADER + 9].copy_from_slice(&time.to_be_bytes());
        let tag = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, &self.secret),
            &packet[..BIND_BYTES - MAC],
        );
        packet[BIND_BYTES - MAC..].copy_from_slice(&tag.as_ref()[..MAC]);
        packet
    }
}

#[derive(Debug)]
struct Route {
    server: SocketAddr,
    allocation: [u8; ALLOCATION],
    slot: u8,
    bound: bool,
}

#[derive(Debug, Default)]
pub(super) struct Routes {
    by_stand_in: HashMap<SocketAddr, Route>,
    by_allocation: HashMap<[u8; ALLOCATION], SocketAddr>,
    made: u32,
}

#[derive(Debug)]
pub(super) struct Leftover {
    data: Vec<u8>,
    stride: usize,
    from: SocketAddr,
}

enum Segment {
    Data(SocketAddr),
    Bound,
    Other,
}

impl Routes {
    fn add(&mut self, grant: &Grant, server: SocketAddr, dual: bool) -> (SocketAddr, bool) {
        if let Some(stand_in) = self.by_allocation.get(&grant.allocation) {
            return (*stand_in, false);
        }
        self.made = self.made.wrapping_add(1);
        let [high, middle, low, last] = self.made.to_be_bytes();
        let stand_in = if dual {
            let [a, b, c, d] = STAND_IN_V6;
            SocketAddr::new(
                IpAddr::V6(Ipv6Addr::new(
                    a,
                    b,
                    c,
                    d,
                    0,
                    0,
                    u16::from_be_bytes([high, middle]),
                    u16::from_be_bytes([low, last]),
                )),
                STAND_IN_PORT,
            )
        } else {
            SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(STAND_IN_V4, middle, low, last)),
                STAND_IN_PORT,
            )
        };
        self.by_stand_in.insert(
            stand_in,
            Route {
                server: plain(server),
                allocation: grant.allocation,
                slot: grant.slot,
                bound: false,
            },
        );
        self.by_allocation.insert(grant.allocation, stand_in);
        (stand_in, true)
    }

    fn remove(&mut self, allocation: [u8; ALLOCATION]) -> Option<SocketAddr> {
        let stand_in = self.by_allocation.remove(&allocation)?;
        self.by_stand_in.remove(&stand_in);
        Some(stand_in)
    }

    pub(super) fn bound(&self, stand_in: SocketAddr) -> Option<bool> {
        self.by_stand_in.get(&stand_in).map(|route| route.bound)
    }

    pub(super) fn wrap(&self, destination: SocketAddr) -> Option<(SocketAddr, [u8; HEADER])> {
        let route = self.by_stand_in.get(&plain(destination))?;
        let mut header = [DATA; HEADER];
        header[1..].copy_from_slice(&route.allocation);
        Some((route.server, header))
    }

    pub(super) fn unwrap(
        &mut self,
        buffer: &mut [u8],
        from: SocketAddr,
        stride: usize,
    ) -> (Option<(SocketAddr, usize, usize)>, Option<Leftover>, bool) {
        let from = plain(from);
        if stride <= HEADER || !self.by_stand_in.values().any(|route| route.server == from) {
            return (None, None, false);
        }
        let (mut run, mut written, mut leftover, mut newly_bound) = (None, 0, None, false);
        for start in (0..buffer.len()).step_by(stride) {
            let end = (start + stride).min(buffer.len());
            match self.segment(&buffer[start..end]) {
                Segment::Data(stand_in) if run.is_none_or(|run| run == stand_in) => {
                    run = Some(stand_in);
                    buffer.copy_within(start + HEADER..end, written);
                    written += end - start - HEADER;
                }
                Segment::Data(_) => {
                    leftover = Some(Leftover {
                        data: buffer[start..].to_vec(),
                        stride,
                        from,
                    });
                    break;
                }
                Segment::Bound => newly_bound = true,
                Segment::Other => {}
            }
        }
        (
            run.map(|stand_in| (stand_in, written, stride - HEADER)),
            leftover,
            newly_bound,
        )
    }

    fn segment(&mut self, segment: &[u8]) -> Segment {
        let Some(stand_in) = segment
            .get(1..HEADER)
            .and_then(|allocation| self.by_allocation.get(allocation))
            .copied()
        else {
            return Segment::Other;
        };
        match segment[0] {
            DATA if segment.len() > HEADER => Segment::Data(stand_in),
            BOUND if segment.len() == HEADER + 1 => {
                if let Some(route) = self.by_stand_in.get_mut(&stand_in)
                    && route.slot == segment[HEADER]
                {
                    let was_bound = route.bound;
                    route.bound = true;
                    if !was_bound {
                        return Segment::Bound;
                    }
                }
                Segment::Other
            }
            _ => Segment::Other,
        }
    }
}

impl Leftover {
    pub(super) fn into_buffer(self, buffer: &mut [u8]) -> Option<(SocketAddr, usize, usize)> {
        let target = buffer.get_mut(..self.data.len())?;
        target.copy_from_slice(&self.data);
        Some((self.from, self.data.len(), self.stride))
    }
}

pub(super) fn wrapped(header: [u8; HEADER], contents: &[u8], segment: Option<usize>) -> Vec<u8> {
    let size = segment.unwrap_or(contents.len()).max(1);
    let mut packet = Vec::with_capacity(contents.len() + contents.len().div_ceil(size) * HEADER);
    for chunk in contents.chunks(size) {
        packet.extend_from_slice(&header);
        packet.extend_from_slice(chunk);
    }
    packet
}

pub(super) const fn wrapped_segment(segment: Option<usize>) -> Option<usize> {
    match segment {
        Some(size) => Some(size + HEADER),
        None => None,
    }
}

pub(super) fn is_stand_in(address: SocketAddr) -> bool {
    match plain(address).ip() {
        IpAddr::V6(ip) => ip.segments()[..4] == STAND_IN_V6,
        IpAddr::V4(ip) => ip.octets()[0] == STAND_IN_V4,
    }
}

fn plain(address: SocketAddr) -> SocketAddr {
    match address {
        SocketAddr::V6(v6) => v6
            .ip()
            .to_ipv4_mapped()
            .map_or(address, |v4| SocketAddr::new(IpAddr::V4(v4), v6.port())),
        SocketAddr::V4(_) => address,
    }
}

impl Peers {
    pub(crate) fn wanted(&self, pipe: Uuid) {
        if let Ok(mut grants) = self.grants.lock() {
            grants.entry(pipe).or_default();
        }
    }

    pub(crate) fn relayed(&self, pipe: Uuid, grant: Grant) {
        if let Ok(mut grants) = self.grants.lock()
            && let Some(waiting) = grants.get_mut(&pipe)
        {
            *waiting = Some(grant);
            self.grants_notify.notify_waiters();
        }
    }

    fn close_relayed_stand_in(&self, stand_in: SocketAddr) {
        if let Ok(dialed) = self.dialed.lock() {
            for joined in dialed
                .values()
                .filter(|joined| joined.stand_in == Some(stand_in))
            {
                joined.connection.close(VarInt::from_u32(0), b"");
            }
        }
        #[cfg(feature = "host")]
        if let Ok(arrived) = self.arrived.lock() {
            for joined in arrived
                .values()
                .filter(|joined| joined.stand_in == Some(stand_in))
            {
                joined.connection.close(VarInt::from_u32(0), b"");
            }
        }
    }

    pub(crate) fn forget_relayed(self: &Arc<Self>, pipe: Uuid) {
        let Some(gone) = self
            .grants
            .lock()
            .ok()
            .and_then(|mut grants| {
                let removed = grants.remove(&pipe);
                self.grants_notify.notify_waiters();
                removed
            })
            .flatten()
        else {
            return;
        };
        let used = self.grants.lock().is_ok_and(|grants| {
            grants
                .values()
                .flatten()
                .any(|grant| grant.allocation == gone.allocation)
        });
        if used {
            return;
        }
        if let Ok(bound) = self.bound.try_lock() {
            if let Some(bound) = bound.as_ref()
                && let Some(stand_in) = bound.socket.forget_route(gone.allocation)
            {
                self.close_relayed_stand_in(stand_in);
            }
            return;
        }
        let peers = Arc::clone(self);
        let allocation = gone.allocation;
        tokio::spawn(async move {
            let still_used = peers.grants.lock().is_ok_and(|grants| {
                grants
                    .values()
                    .flatten()
                    .any(|grant| grant.allocation == allocation)
            });
            if still_used {
                return;
            }
            let stand_in = peers
                .bound
                .lock()
                .await
                .as_ref()
                .and_then(|bound| bound.socket.forget_route(allocation));
            if let Some(stand_in) = stand_in {
                peers.close_relayed_stand_in(stand_in);
            }
        });
    }

    pub(super) async fn routed(&self, stand_in: SocketAddr) -> bool {
        self.bound
            .lock()
            .await
            .as_ref()
            .is_some_and(|bound| bound.socket.bound(stand_in).is_some())
    }

    pub(crate) fn relays(&self) -> bool {
        self.relay.lock().is_ok_and(|relay| relay.is_some())
    }

    pub(super) fn release_unused_relay(&self, pipe: Uuid, bound: &Bound) {
        let Some(allocation) = self.grants.lock().ok().and_then(|grants| {
            let allocation = grants.get(&pipe)?.as_ref()?.allocation;
            let shared = grants.iter().any(|(other, grant)| {
                *other != pipe && grant.as_ref().is_some_and(|g| g.allocation == allocation)
            });
            (!shared).then_some(allocation)
        }) else {
            return;
        };
        let stand_in = bound.socket.stand_in_of(allocation);
        let in_use = stand_in.is_some()
            && (self.dialed.lock().is_ok_and(|dialed| {
                dialed
                    .values()
                    .any(|joined| joined.open() && joined.stand_in == stand_in)
            }) || {
                #[cfg(feature = "host")]
                {
                    self.arrived.lock().is_ok_and(|arrived| {
                        arrived
                            .values()
                            .any(|joined| joined.open() && joined.stand_in == stand_in)
                    })
                }
                #[cfg(not(feature = "host"))]
                {
                    false
                }
            });
        if !in_use {
            let _ = bound.socket.forget_route(allocation);
        }
    }

    pub(super) async fn wait_relay_route(&self, pipe: Uuid, bound: &Bound) -> Option<SocketAddr> {
        let grant = loop {
            let notified = self.grants_notify.notified();
            match self.grants.lock().ok()?.get(&pipe) {
                Some(Some(grant)) => break grant.clone(),
                Some(None) => {}
                None => return None,
            }
            notified.await;
        };
        let server = self.relay_server().await?;
        Some(bound.socket.route(&grant, server))
    }

    pub(super) async fn through_relay(&self, pipe: Uuid, bound: &Bound) -> Option<SocketAddr> {
        let stand_in = tokio::time::timeout(ARRIVAL, self.wait_relay_route(pipe, bound))
            .await
            .ok()
            .flatten()?;
        let until = tokio::time::Instant::now() + REBIND * 2;
        loop {
            let notified = bound.socket.0.bound_notify.notified();
            if bound.socket.bound(stand_in)? {
                return Some(stand_in);
            }
            if tokio::time::timeout_at(until, notified).await.is_err() {
                return None;
            }
        }
    }

    async fn relay_server(&self) -> Option<SocketAddr> {
        let relay = self.relay.lock().ok()?.clone()?;
        if let Ok(cached) = self.relay_address.lock()
            && let Some((host, at, address)) = cached.as_ref()
            && *host == relay
            && at.elapsed() < RELAY_DNS_KEPT
        {
            return Some(*address);
        }
        let found = tokio::time::timeout(STUN_WAIT, tokio::net::lookup_host(relay.as_str()))
            .await
            .ok()?
            .ok()?
            .collect::<Vec<_>>();
        let chosen = found
            .iter()
            .find(|address| address.is_ipv4())
            .or_else(|| found.first())
            .copied()?;
        if let Ok(mut cached) = self.relay_address.lock() {
            *cached = Some((relay, tokio::time::Instant::now(), chosen));
        }
        Some(chosen)
    }
}

impl Demux {
    fn route(&self, grant: &Grant, server: SocketAddr) -> SocketAddr {
        let Ok(mut routes) = self.0.relays.lock() else {
            return server;
        };
        let (stand_in, new) = routes.add(grant, server, self.0.dual);
        drop(routes);
        if new {
            tokio::spawn(keep_bound(
                Arc::downgrade(&self.0),
                stand_in,
                grant.clone(),
                server,
            ));
        }
        stand_in
    }

    fn stand_in_of(&self, allocation: [u8; ALLOCATION]) -> Option<SocketAddr> {
        self.0
            .relays
            .lock()
            .ok()?
            .by_allocation
            .get(&allocation)
            .copied()
    }

    fn forget_route(&self, allocation: [u8; ALLOCATION]) -> Option<SocketAddr> {
        self.0.relays.lock().ok()?.remove(allocation)
    }

    fn bound(&self, stand_in: SocketAddr) -> Option<bool> {
        self.0.relays.lock().ok()?.bound(stand_in)
    }
}

async fn keep_bound(socket: Weak<Shared>, stand_in: SocketAddr, grant: Grant, server: SocketAddr) {
    let mut binds = 0_u32;
    loop {
        let Some(shared) = socket.upgrade() else {
            return;
        };
        let Some(bound) = shared
            .relays
            .lock()
            .ok()
            .and_then(|routes| routes.bound(stand_in))
        else {
            return;
        };
        drop(Demux(shared).send_to(server, &grant.bind()));
        binds = binds.saturating_add(1);
        let quick = !bound && binds <= QUICK_BINDS;
        tokio::time::sleep(if quick { REBIND } else { KEEP_BOUND }).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(allocation: u8, slot: u8) -> Grant {
        Grant {
            allocation: [allocation; ALLOCATION],
            slot,
            secret: [7; SECRET],
            server_time: 1_000,
            given: SystemTime::now(),
        }
    }

    fn data(allocation: u8, payload: &[u8]) -> Vec<u8> {
        let mut header = [DATA; HEADER];
        header[1..].fill(allocation);
        wrapped(header, payload, None)
    }

    #[tokio::test]
    async fn a_batch_of_relayed_segments_hands_on_one_peer_at_a_time() {
        let server: SocketAddr = "203.0.113.5:3478".parse().unwrap();
        let mut routes = Routes::default();
        let (first, _) = routes.add(&grant(1, 0), server, true);
        let (second, _) = routes.add(&grant(2, 1), server, true);
        let mut batch = [
            data(1, b"aaaa"),
            data(1, b"bbbb"),
            data(2, b"cccc"),
            data(1, b"dd"),
        ]
        .concat();
        let mapped = SocketAddr::new(
            IpAddr::V6(Ipv4Addr::new(203, 0, 113, 5).to_ipv6_mapped()),
            3478,
        );
        let (handed, leftover, _) = routes.unwrap(&mut batch, mapped, HEADER + 4);
        assert_eq!(handed, Some((first, 8, 4)));
        assert_eq!(&batch[..8], b"aaaabbbb");
        let leftover = leftover.unwrap();
        let mut again = vec![0; 64];
        let (from, length, stride) = leftover.into_buffer(&mut again).unwrap();
        let (handed, leftover, _) = routes.unwrap(&mut again[..length], from, stride);
        assert_eq!(handed, Some((second, 4, 4)));
        assert_eq!(&again[..4], b"cccc");
        let mut last = vec![0; 64];
        let (from, length, stride) = leftover.unwrap().into_buffer(&mut last).unwrap();
        assert_eq!(
            routes.unwrap(&mut last[..length], from, stride).0,
            Some((first, 2, 4))
        );
        assert_eq!(&last[..2], b"dd");
        let (stranger, _, _) = routes.unwrap(
            &mut data(1, b"eeee"),
            "198.51.100.1:3478".parse().unwrap(),
            HEADER + 4,
        );
        assert_eq!(stranger, None);
    }

    #[test]
    fn a_bind_has_the_bytes_of_the_shared_vector() {
        let contract: Value = serde_json::from_str(
            &std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../protocol/terminal-connections.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let vector = &contract["relay"]["bindVector"];
        let bytes = |name: &str| -> Vec<u8> {
            let text = vector[name].as_str().unwrap();
            (0..text.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
                .collect()
        };
        let grant = Grant {
            allocation: bytes("allocationHex").try_into().unwrap(),
            slot: u8::try_from(vector["slot"].as_u64().unwrap()).unwrap(),
            secret: bytes("secretHex").try_into().unwrap(),
            server_time: 0,
            given: SystemTime::now(),
        };
        assert_eq!(
            grant.bind_at(vector["time"].as_i64().unwrap()).to_vec(),
            bytes("bindHex")
        );
    }

    #[tokio::test]
    async fn a_bound_answer_marks_only_the_slot_that_this_device_holds() {
        let server: SocketAddr = "203.0.113.5:3478".parse().unwrap();
        let mut routes = Routes::default();
        let (stand_in, _) = routes.add(&grant(3, 1), server, false);
        assert!(stand_in.is_ipv4());
        let other_slot = grant(3, 0).bind();
        let mut answer = other_slot[..=HEADER].to_vec();
        answer[0] = BOUND;
        routes.unwrap(&mut answer.clone(), server, answer.len());
        assert_eq!(routes.bound(stand_in), Some(false));
        answer[HEADER] = 1;
        routes.unwrap(&mut answer.clone(), server, answer.len());
        assert_eq!(routes.bound(stand_in), Some(true));
        let (relay, header) = routes.wrap(stand_in).unwrap();
        assert_eq!((relay, header), (server, [DATA, 3, 3, 3, 3, 3, 3, 3]));
    }

    #[test]
    fn retired_relay_stand_in_addresses_are_recognized_and_never_routed_raw() {
        let server: SocketAddr = "203.0.113.5:3478".parse().unwrap();
        let mut routes = Routes::default();
        let (v4, _) = routes.add(&grant(1, 0), server, false);
        let (v6, _) = routes.add(&grant(2, 0), server, true);
        assert!(is_stand_in(v4));
        assert!(is_stand_in(v6));
        if let IpAddr::V4(ip) = v4.ip() {
            assert!(is_stand_in(SocketAddr::new(
                IpAddr::V6(ip.to_ipv6_mapped()),
                v4.port()
            )));
        }
        assert!(!is_stand_in("192.168.1.10:3478".parse().unwrap()));
        assert!(!is_stand_in("203.0.113.5:3478".parse().unwrap()));
        assert!(!is_stand_in("[fd00::1]:3478".parse().unwrap()));
    }
}
