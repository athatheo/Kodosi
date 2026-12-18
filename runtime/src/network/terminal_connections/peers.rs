use std::{
    collections::{HashMap, VecDeque},
    fmt, io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    num::NonZeroUsize,
    pin::Pin,
    sync::{
        Mutex as Locked, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicUsize},
    },
    task::{Context, Poll, ready},
};

use futures_util::stream::FuturesUnordered;
#[cfg(feature = "host")]
use noq::crypto::rustls::QuicServerConfig;
use noq::{
    AsyncUdpSocket, TokioRuntime, UdpSender, VarInt,
    crypto::rustls::QuicClientConfig,
    udp::{RecvMeta, Transmit, UdpSocketState},
};
use rustls::{crypto::aws_lc_rs::cipher_suite, pki_types::CertificateDer};
#[cfg(feature = "host")]
use std::sync::atomic::AtomicU16;
use stream::media;
use tokio::{
    io::Interest,
    sync::{Mutex, Notify, watch},
};

use super::{
    channel::{ChannelKeys, device_key},
    scream, *,
};
#[cfg(feature = "host")]
use crate::protocol::ComputerSystem;

mod relay;
#[cfg(test)]
pub(super) mod tests;

pub(super) use relay::Grant;

const STUN_WAIT: Duration = Duration::from_millis(800);
const STUN_GRACE: Duration = Duration::from_millis(150);
const STUN_KEPT: Duration = Duration::from_secs(30);
const RELAY_DNS_KEPT: Duration = Duration::from_secs(300);
const STUN_COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
const DIAL: Duration = Duration::from_secs(2);
const RELAY_HEAD_START: Duration = Duration::from_millis(500);
const DIAL_SPACING: Duration = Duration::from_millis(40);
#[cfg(feature = "host")]
const PUNCH_SPACING: Duration = Duration::from_millis(100);
const ARRIVAL: Duration = Duration::from_secs(5);
const KEEP_ALIVE: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(25);
const UNUSED: Duration = Duration::from_mins(1);
const SWEEP: Duration = Duration::from_secs(15);
const MOST_CONNECTIONS: usize = 64;
const MOST_STREAMS: u32 = 256;
const LANE_MESSAGE: usize = 1024 * 1024;
const SERVER_NAME: &str = "kodosi.invalid";
const PORTS: std::ops::RangeInclusive<u16> = 47360..=47379;
const TAKEN: u8 = 1;
const REFUSED: u8 = 0;
#[cfg(feature = "host")]
const MOST_HANDSHAKES: usize = 32;
const MOST_RESETS: u32 = 64;
const DATAGRAMS_WAITING: usize = 8 * 1024;
const DATAGRAMS_ARRIVING: usize = 4 * 1024 * 1024;
const ACK_AFTER: u32 = 8;
const ACK_DELAY: Duration = Duration::from_millis(5);
#[cfg(feature = "host")]
const FLOW_REPORTS: usize = 64;
const FLOW_SHARDS: usize = 4096;
const LEAST_DATAGRAM: usize = 1162;
const FIRST_RTT: Duration = Duration::from_millis(50);

pub(crate) struct Peers {
    keys: Arc<ChannelKeys>,
    networks: fn() -> Vec<Network>,
    relay: Locked<Option<String>>,
    grants: Locked<HashMap<Uuid, Option<Grant>>>,
    grants_notify: Notify,
    bound: Mutex<Option<Arc<Bound>>>,
    #[cfg(feature = "host")]
    expected: Locked<HashMap<(Vec<u8>, Uuid), oneshot::Sender<Lane>>>,
    changes: watch::Sender<u64>,
}

struct Bound {
    endpoint: noq::Endpoint,
    socket: Arc<Demux>,
    client: noq::ClientConfig,
    servers: Mutex<Option<Addresses>>,
    reflexive: Mutex<Option<Addresses>>,
    dialed: Locked<HashMap<Vec<u8>, Arc<Joined>>>,
    dialing: Locked<HashMap<Vec<u8>, Arc<Mutex<()>>>>,
    #[cfg(feature = "host")]
    arrived: Locked<HashMap<Vec<u8>, Arc<Joined>>>,
}

struct Addresses {
    relay: String,
    until: tokio::time::Instant,
    pair: [Option<SocketAddr>; 2],
}

impl Addresses {
    fn current(&self, relay: &str) -> bool {
        self.relay == relay && self.until > tokio::time::Instant::now()
    }
}

impl Bound {
    async fn servers(&self, relay: &str) -> [Option<SocketAddr>; 2] {
        let mut servers = self.servers.lock().await;
        if let Some(known) = servers.as_ref().filter(|known| known.current(relay)) {
            return known.pair;
        }
        let Ok(Ok(found)) = tokio::time::timeout(STUN_WAIT, tokio::net::lookup_host(relay)).await
        else {
            return [None, None];
        };
        let mut pair = [None, None];
        for address in found {
            pair[usize::from(address.is_ipv6())].get_or_insert(address);
        }
        *servers = Some(Addresses {
            relay: relay.to_owned(),
            until: tokio::time::Instant::now() + RELAY_DNS_KEPT,
            pair,
        });
        pair
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        self.endpoint.close(VarInt::from_u32(0), b"");
    }
}

struct Joined {
    connection: noq::Connection,
    stand_in: Option<SocketAddr>,
    uses: AtomicUsize,
    unused_since: Locked<tokio::time::Instant>,
    flows: Locked<HashMap<(u8, u16), mpsc::Sender<Bytes>>>,
    sorting: Locked<Option<tokio::task::AbortHandle>>,
    #[cfg(feature = "host")]
    next_flow: AtomicU16,
    #[cfg(feature = "host")]
    rates: Locked<Option<Arc<scream::Rates>>>,
}

impl Joined {
    fn new(connection: noq::Connection, address: SocketAddr) -> Arc<Self> {
        let joined = Arc::new(Self {
            connection: connection.clone(),
            stand_in: relay::is_stand_in(address).then_some(address),
            uses: AtomicUsize::new(0),
            unused_since: Locked::new(tokio::time::Instant::now()),
            flows: Locked::new(HashMap::new()),
            sorting: Locked::new(None),
            #[cfg(feature = "host")]
            next_flow: AtomicU16::new(0),
            #[cfg(feature = "host")]
            rates: Locked::new(None),
        });
        let sorting = tokio::spawn(sort_datagrams(Arc::downgrade(&joined), connection));
        if let Ok(mut kept) = joined.sorting.lock() {
            *kept = Some(sorting.abort_handle());
        }
        joined
    }

    fn open(&self) -> bool {
        self.connection.close_reason().is_none()
    }

    fn unused_for(&self, now: tokio::time::Instant) -> Duration {
        if self.uses.load(Ordering::Acquire) > 0 {
            return Duration::ZERO;
        }
        self.unused_since.lock().map_or(Duration::ZERO, |since| {
            now.saturating_duration_since(*since)
        })
    }
}

async fn sort_datagrams(joined: Weak<Joined>, connection: noq::Connection) {
    while let Ok(datagram) = connection.read_datagram().await {
        let Some(joined) = joined.upgrade() else {
            return;
        };
        let Some(route) = media::route(&datagram) else {
            continue;
        };
        let Ok(mut flows) = joined.flows.lock() else {
            return;
        };
        let gone = flows.get(&route).is_some_and(|flow| {
            matches!(
                flow.try_send(datagram),
                Err(mpsc::error::TrySendError::Closed(_))
            )
        });
        if gone {
            flows.remove(&route);
        }
    }
}

#[derive(Clone)]
pub(super) struct Media(Arc<Joined>);

impl Media {
    #[cfg(feature = "host")]
    pub(super) fn host(&self) -> Option<(u16, mpsc::Receiver<Bytes>)> {
        let (sender, reports) = mpsc::channel(FLOW_REPORTS);
        let flow = {
            let mut flows = self.0.flows.lock().ok()?;
            flows.retain(|_, flow| !flow.is_closed());
            let flow = (0..=u16::MAX)
                .map(|_| self.0.next_flow.fetch_add(1, Ordering::Relaxed))
                .find(|flow| !flows.contains_key(&(media::REPORT, *flow)))?;
            flows.insert((media::REPORT, flow), sender);
            flow
        };
        Some((flow, reports))
    }

    pub(super) fn view(&self, flow: u16) -> Option<mpsc::Receiver<Bytes>> {
        let (sender, shards) = mpsc::channel(FLOW_SHARDS);
        let mut flows = self.0.flows.lock().ok()?;
        flows.retain(|_, flow| !flow.is_closed());
        if flows.contains_key(&(media::SHARD, flow)) || flows.contains_key(&(media::SOUND, flow)) {
            return None;
        }
        flows.insert((media::SOUND, flow), sender.clone());
        flows.insert((media::SHARD, flow), sender);
        Some(shards)
    }

    #[cfg(feature = "host")]
    pub(super) fn hosted(&self) -> usize {
        self.0.flows.lock().map_or(1, |flows| {
            flows
                .iter()
                .filter(|((kind, _), flow)| *kind == media::REPORT && !flow.is_closed())
                .count()
        })
    }

    #[cfg(feature = "host")]
    pub(super) async fn send_when_room(&self, datagram: Bytes) -> bool {
        match self.0.connection.send_datagram_wait(datagram).await {
            Ok(()) | Err(noq::SendDatagramError::TooLarge) => true,
            Err(_) => false,
        }
    }

    pub(super) fn report(&self, report: Bytes) {
        drop(self.0.connection.send_datagram(report));
    }

    pub(super) fn datagram_bytes(&self) -> usize {
        self.0
            .connection
            .max_datagram_size()
            .unwrap_or(LEAST_DATAGRAM)
    }

    pub(super) fn rtt(&self) -> Duration {
        self.0
            .connection
            .rtt(noq::PathId::ZERO)
            .unwrap_or(FIRST_RTT)
    }

    #[cfg(feature = "host")]
    pub(super) fn carried(&self) -> Option<u64> {
        self.rates().map(|rates| rates.carried())
    }

    #[cfg(feature = "host")]
    pub(super) fn link(&self) -> media::Link {
        let hosted = u64::try_from(self.hosted().max(1)).unwrap_or(1);
        media::Link {
            rtt: self.rtt(),
            pacing: self.rates().map_or(0, |rates| rates.pacing()) / hosted,
            ahead: DATAGRAMS_WAITING.saturating_sub(self.0.connection.datagram_send_buffer_space()),
        }
    }

    #[cfg(feature = "host")]
    fn rates(&self) -> Option<Arc<scream::Rates>> {
        let mut kept = self.0.rates.lock().ok()?;
        if kept.is_none() {
            *kept = scream::rates(self.0.connection.congestion_state(noq::PathId::ZERO)?);
        }
        kept.as_ref().map(Arc::clone)
    }

    pub(super) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Drop for Joined {
    fn drop(&mut self) {
        if let Some(sorting) = self.sorting.get_mut().ok().and_then(Option::take) {
            sorting.abort();
        }
    }
}

struct Use(Arc<Joined>);

impl Use {
    fn new(joined: &Arc<Joined>) -> Self {
        joined.uses.fetch_add(1, Ordering::AcqRel);
        Self(Arc::clone(joined))
    }
}

impl Drop for Use {
    fn drop(&mut self) {
        if self.0.uses.fetch_sub(1, Ordering::AcqRel) == 1
            && let Ok(mut since) = self.0.unused_since.lock()
        {
            *since = tokio::time::Instant::now();
        }
    }
}

const LANE_QUEUE: usize = 32;

pub(super) struct Lane {
    writer: Writer,
    reader: mpsc::Receiver<Vec<u8>>,
    writing: Option<Write>,
    used: Option<Use>,
}

pub(super) enum LaneEvent {
    Received(Vec<u8>),
    Sent,
    Lost,
}

enum Writer {
    Quic(noq::SendStream),
    #[cfg(test)]
    Memory(mpsc::Sender<Vec<u8>>, CancellationToken),
}

struct Write {
    since: tokio::time::Instant,
    parts: [Bytes; 2],
    first: usize,
}

impl Write {
    async fn flush(&mut self, writer: &mut Writer) -> Result<()> {
        match writer {
            Writer::Quic(send) => {
                // Each individual write is cancel-safe. Keep both the partial
                // chunk and the cursor on the lane across route events.
                let count = self.parts.len();
                let mut rest = &mut self.parts[self.first..];
                while !rest.is_empty() {
                    send.write_many_chunks(&mut rest)
                        .await
                        .map_err(|_| Error::Closed)?;
                    self.first = count - rest.len();
                }
            }
            #[cfg(test)]
            Writer::Memory(sender, _) => {
                let permit = sender.reserve().await.map_err(|_| Error::Closed)?;
                permit.send([&self.parts[0][4..], &self.parts[1]].concat());
            }
        }
        Ok(())
    }
}

enum OpenLane {
    Opened(Lane),
    Refused,
    Broken,
}

impl Lane {
    fn quic(send: noq::SendStream, receive: noq::RecvStream, used: Use) -> Self {
        let (messages, reader) = mpsc::channel(LANE_QUEUE);
        tokio::spawn(read_lane(receive, messages));
        Self {
            writer: Writer::Quic(send),
            reader,
            writing: None,
            used: Some(used),
        }
    }

    pub(super) fn queue(&mut self, prefix: &[u8], payload: Bytes) -> Result<()> {
        if self.writing.is_some() {
            return Err(Error::Closed);
        }
        let length = u32::try_from(prefix.len() + payload.len()).map_err(|_| Error::Closed)?;
        let mut header = Vec::with_capacity(4 + prefix.len());
        header.extend_from_slice(&length.to_be_bytes());
        header.extend_from_slice(prefix);
        self.writing = Some(Write {
            since: tokio::time::Instant::now(),
            parts: [header.into(), payload],
            first: 0,
        });
        Ok(())
    }

    pub(super) fn writing_since(&self) -> Option<tokio::time::Instant> {
        self.writing.as_ref().map(|write| write.since)
    }

    pub(super) async fn next(&mut self) -> LaneEvent {
        let received = if let Some(write) = &mut self.writing {
            tokio::select! {
                biased;
                result = write.flush(&mut self.writer) => {
                    if result.is_err() {
                        return LaneEvent::Lost;
                    }
                    self.writing = None;
                    return LaneEvent::Sent;
                }
                message = self.reader.recv() => message,
            }
        } else {
            self.reader.recv().await
        };
        received.map_or(LaneEvent::Lost, LaneEvent::Received)
    }

    pub(super) fn media(&self) -> Option<Media> {
        self.used.as_ref().map(|used| Media(Arc::clone(&used.0)))
    }

    pub(super) fn forwarded(&self) -> bool {
        self.used
            .as_ref()
            .is_some_and(|used| used.0.stand_in.is_some())
    }

    pub(super) fn abandon(mut self) {
        self.reset();
    }

    fn reset(&mut self) {
        self.writing = None;
        match &mut self.writer {
            Writer::Quic(send) => {
                drop(send.reset(VarInt::from_u32(0)));
                if let Some(used) = &self.used
                    && used.0.uses.load(Ordering::Acquire) <= 1
                {
                    used.0.connection.close(VarInt::from_u32(0), b"");
                }
            }
            #[cfg(test)]
            Writer::Memory(_, wire) => wire.cancel(),
        }
    }

    #[cfg(test)]
    pub(super) fn memory(
        writer: mpsc::Sender<Vec<u8>>,
        reader: mpsc::Receiver<Vec<u8>>,
        wire: CancellationToken,
    ) -> Self {
        Self {
            writer: Writer::Memory(writer, wire),
            reader,
            writing: None,
            used: None,
        }
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        // Dropping a QUIC stream normally finishes it, even if only the
        // length prefix made it to the peer.
        if self.writing.is_some() {
            self.reset();
        }
    }
}

async fn open_lane(joined: &Arc<Joined>, pipe: Uuid) -> OpenLane {
    let used = Use::new(joined);
    let opened = async {
        let (mut send, mut receive) = joined
            .connection
            .open_bi()
            .await
            .map_err(|_| OpenLane::Broken)?;
        send.write_all(pipe.as_bytes())
            .await
            .map_err(|_| OpenLane::Broken)?;
        let mut taken = [0];
        receive
            .read_exact(&mut taken)
            .await
            .map_err(|_| OpenLane::Broken)?;
        match taken[0] {
            TAKEN => Ok((send, receive)),
            REFUSED => Err(OpenLane::Refused),
            _ => Err(OpenLane::Broken),
        }
    };
    match tokio::time::timeout(ARRIVAL, opened).await {
        Ok(Ok((send, receive))) => OpenLane::Opened(Lane::quic(send, receive, used)),
        Ok(Err(outcome)) => outcome,
        Err(_) => OpenLane::Broken,
    }
}

async fn read_lane(mut receive: noq::RecvStream, messages: mpsc::Sender<Vec<u8>>) {
    loop {
        let Ok(permit) = messages.reserve().await else {
            drop(receive.stop(VarInt::from_u32(0)));
            return;
        };
        let message = tokio::select! {
            () = messages.closed() => {
                drop(receive.stop(VarInt::from_u32(0)));
                return;
            }
            message = read_message(&mut receive) => message,
        };
        let Some(message) = message else {
            return;
        };
        permit.send(message);
    }
}

async fn read_message(receive: &mut noq::RecvStream) -> Option<Vec<u8>> {
    let mut length = [0; 4];
    receive.read_exact(&mut length).await.ok()?;
    let length = usize::try_from(u32::from_be_bytes(length)).ok()?;
    if length > LANE_MESSAGE {
        return None;
    }
    let mut message = vec![0; length];
    receive.read_exact(&mut message).await.ok()?;
    Some(message)
}

impl Peers {
    pub(crate) fn new(keys: Arc<ChannelKeys>) -> Arc<Self> {
        Self::with(keys, own_networks)
    }

    #[cfg(all(test, feature = "host"))]
    pub(super) fn on_loopback(keys: Arc<ChannelKeys>) -> Arc<Self> {
        let loopback = || {
            vec![Network {
                ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
                mask: IpAddr::V4(Ipv4Addr::new(255, 0, 0, 0)),
            }]
        };
        Self::with(keys, loopback)
    }

    fn with(keys: Arc<ChannelKeys>, networks: fn() -> Vec<Network>) -> Arc<Self> {
        Arc::new(Self {
            keys,
            networks,
            relay: Locked::new(None),
            grants: Locked::new(HashMap::new()),
            grants_notify: Notify::new(),
            bound: Mutex::new(None),
            #[cfg(feature = "host")]
            expected: Locked::new(HashMap::new()),
            changes: watch::Sender::new(0),
        })
    }

    pub(crate) fn uses(&self, keys: &Arc<ChannelKeys>) -> bool {
        Arc::ptr_eq(&self.keys, keys)
    }

    pub(crate) fn relay_at(&self, relay: Option<String>) {
        if let Ok(mut kept) = self.relay.lock() {
            *kept = relay;
        }
    }

    pub(super) async fn addresses(self: &Arc<Self>) -> Vec<SocketAddr> {
        let Ok(bound) = self.bind().await else {
            return Vec::new();
        };
        let Ok(local) = bound.socket.local_addr() else {
            return Vec::new();
        };
        let dual = local.is_ipv6();
        let mut addresses = self.reflexive(&bound, dual).await;
        let mut networks = (self.networks)()
            .into_iter()
            .filter(|network| dual || network.ip.is_ipv4())
            .collect::<Vec<_>>();
        networks.sort_by_key(|network| match network.ip {
            IpAddr::V6(_) => 0,
            IpAddr::V4(ip) if !ip.is_private() => 1,
            IpAddr::V4(ip) if ip.octets()[0] == 172 => 3,
            IpAddr::V4(_) => 2,
        });
        addresses.extend(
            networks
                .into_iter()
                .map(|network| SocketAddr::new(network.ip, local.port())),
        );
        let mut seen = Vec::new();
        addresses.retain(|address| {
            let new = !seen.contains(address);
            seen.push(*address);
            new
        });
        addresses.truncate(wire::MOST_DIRECT_ADDRESSES);
        addresses
    }

    pub(super) async fn reach(
        self: &Arc<Self>,
        host_key: &[u8],
        theirs: &[SocketAddr],
        pipe: Uuid,
    ) -> Option<Lane> {
        let bound = self.bind().await.ok()?;
        let dual = bound.socket.local_addr().ok()?.is_ipv6();
        let candidates = usable(theirs, &(self.networks)(), dual);
        if candidates.is_empty() {
            if let Some(lane) = bound.reach_at(host_key, candidates, pipe).await {
                return Some(lane);
            }
            let stand_in = self.through_relay(pipe, &bound).await?;
            return bound
                .reach_at(host_key, vec![(stand_in, false)], pipe)
                .await;
        }
        let direct_done = Notify::new();
        let direct = async {
            let lane = bound.reach_at(host_key, candidates, pipe).await;
            direct_done.notify_one();
            lane
        };
        let prebind = async {
            tokio::select! {
                () = tokio::time::sleep(RELAY_HEAD_START) => {}
                () = direct_done.notified() => {}
            }
            self.through_relay(pipe, &bound).await
        };
        tokio::pin!(direct, prebind);
        let stand_in = tokio::select! {
            lane = &mut direct => {
                if let Some(lane) = lane {
                    self.release_unused_relay(pipe, &bound);
                    return Some(lane);
                }
                prebind.await?
            }
            stand_in = &mut prebind => {
                if let Some(lane) = direct.await {
                    self.release_unused_relay(pipe, &bound);
                    return Some(lane);
                }
                stand_in?
            }
        };
        bound
            .reach_at(host_key, vec![(stand_in, false)], pipe)
            .await
    }
}

impl Bound {
    async fn reach_at(
        &self,
        host_key: &[u8],
        candidates: Vec<(SocketAddr, bool)>,
        pipe: Uuid,
    ) -> Option<Lane> {
        let turn = {
            let mut dialing = self.dialing.lock().ok()?;
            Arc::clone(dialing.entry(host_key.to_vec()).or_default())
        };
        let _turn = turn.lock().await;
        let mut kept = self
            .dialed
            .lock()
            .ok()?
            .get(host_key)
            .filter(|joined| joined.open())
            .map(Arc::clone);
        if let Some(stand_in) = kept.as_ref().and_then(|joined| joined.stand_in)
            && self.socket.bound(stand_in).is_none()
            && let Some(stale) = kept.take()
        {
            stale.connection.close(VarInt::from_u32(0), b"");
        }
        if let Some(joined) = kept {
            match open_lane(&joined, pipe).await {
                OpenLane::Opened(lane) => return Some(lane),
                OpenLane::Refused => return None,
                OpenLane::Broken => joined.connection.close(VarInt::from_u32(0), b""),
            }
        }
        let joined = self.dial(host_key, candidates).await?;
        match open_lane(&joined, pipe).await {
            OpenLane::Opened(lane) => Some(lane),
            OpenLane::Refused | OpenLane::Broken => None,
        }
    }

    async fn dial(
        &self,
        host_key: &[u8],
        candidates: Vec<(SocketAddr, bool)>,
    ) -> Option<Arc<Joined>> {
        if self.dialed.lock().ok()?.len() >= MOST_CONNECTIONS {
            return None;
        }
        let attempts = candidates
            .into_iter()
            .zip(0_u32..)
            .map(|((address, lan), index)| async move {
                tokio::time::sleep(DIAL_SPACING * index).await;
                let connection = self
                    .endpoint
                    .connect_with(self.client.clone(), address, SERVER_NAME)
                    .ok()?
                    .await
                    .ok()?;
                (identity(&connection).ok()?.as_slice() == host_key)
                    .then_some((connection, lan, address))
            })
            .collect::<FuturesUnordered<_>>();
        let (connection, lan, address) = tokio::time::timeout(DIAL, first(attempts))
            .await
            .ok()
            .flatten()?;
        if relay::is_stand_in(address) {
            tracing::info!("this device reached another device through the relay");
        } else {
            tracing::info!(
                lan,
                "this device reached another device of its person straight"
            );
        }
        let joined = Joined::new(connection, address);
        self.dialed
            .lock()
            .ok()?
            .insert(host_key.to_vec(), Arc::clone(&joined));
        Some(joined)
    }
}

impl Peers {
    #[cfg(feature = "host")]
    pub(super) fn expect(self: &Arc<Self>, viewer_key: &[u8], pipe: Uuid) -> Expected {
        let (sender, lane) = oneshot::channel();
        let key = (viewer_key.to_vec(), pipe);
        if let Ok(mut expected) = self.expected.lock() {
            expected.insert(key.clone(), sender);
        }
        Expected {
            peers: Arc::clone(self),
            key,
            lane,
        }
    }

    async fn bind(self: &Arc<Self>) -> Result<Arc<Bound>> {
        let mut bound = self.bound.lock().await;
        if let Some(bound) = bound.as_ref().filter(|bound| !bound.socket.broken()) {
            return Ok(Arc::clone(bound));
        }
        let socket =
            Demux::new(udp_socket().map_err(|_| Error::Closed)?).map_err(|_| Error::Closed)?;
        let mut config = noq::EndpointConfig::default();
        config.grease_quic_bit(false);
        #[cfg(feature = "host")]
        let server = Some(self.server()?);
        #[cfg(not(feature = "host"))]
        let server = None;
        let endpoint = noq::Endpoint::new_with_abstract_socket(
            config,
            server,
            Box::new(socket.receiver()),
            Arc::new(TokioRuntime),
        )
        .map_err(|_| Error::Closed)?;
        let client = self.client()?;
        let fresh = Arc::new(Bound {
            endpoint,
            socket,
            client,
            servers: Mutex::new(None),
            reflexive: Mutex::new(None),
            dialed: Locked::new(HashMap::new()),
            dialing: Locked::new(HashMap::new()),
            #[cfg(feature = "host")]
            arrived: Locked::new(HashMap::new()),
        });
        #[cfg(feature = "host")]
        tokio::spawn(accept(
            Arc::downgrade(self),
            Arc::downgrade(&fresh),
            fresh.endpoint.clone(),
        ));
        tokio::spawn(sweep(Arc::downgrade(self), Arc::downgrade(&fresh)));
        *bound = Some(Arc::clone(&fresh));
        drop(bound);
        Ok(fresh)
    }

    pub(crate) fn network_changed(self: &Arc<Self>) {
        if let Ok(mut bound) = self.bound.try_lock() {
            *bound = None;
            drop(bound);
            self.changes.send_modify(|changes| *changes += 1);
            return;
        }
        let peers = Arc::clone(self);
        tokio::spawn(async move {
            peers.forget_bound().await;
            peers.changes.send_modify(|changes| *changes += 1);
        });
    }

    pub(super) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) async fn forget_bound(&self) {
        *self.bound.lock().await = None;
    }

    fn client(&self) -> Result<noq::ClientConfig> {
        let crypto = QuicClientConfig::with_initial(self.keys.direct_client(), initial_suite()?)
            .map_err(|_| invalid("The direct connection settings are not valid."))?;
        let mut client = noq::ClientConfig::new(Arc::new(crypto));
        client.transport_config(transport());
        Ok(client)
    }

    pub(crate) async fn public_ipv4(self: &Arc<Self>) -> Option<Ipv4Addr> {
        let bound = self.bind().await.ok()?;
        let dual = bound.socket.local_addr().ok()?.is_ipv6();
        self.reflexive(&bound, dual)
            .await
            .into_iter()
            .find_map(|address| match address.ip() {
                IpAddr::V4(ip) => Some(ip),
                IpAddr::V6(ip) => ip.to_ipv4_mapped(),
            })
    }

    #[cfg(feature = "host")]
    fn server(&self) -> Result<noq::ServerConfig> {
        let crypto = QuicServerConfig::with_initial(self.keys.direct_server(), initial_suite()?)
            .map_err(|_| invalid("The direct connection settings are not valid."))?;
        let mut server = noq::ServerConfig::with_crypto(Arc::new(crypto));
        server.transport_config(transport());
        Ok(server)
    }

    async fn reflexive(&self, bound: &Bound, dual: bool) -> Vec<SocketAddr> {
        let Some(server) = self.relay.lock().ok().and_then(|relay| relay.clone()) else {
            return Vec::new();
        };
        let mut kept = bound.reflexive.lock().await;
        if let Some(known) = kept.as_ref().filter(|known| known.current(&server)) {
            return known.pair.into_iter().flatten().collect();
        }
        let [ipv4, ipv6] = bound.servers(&server).await;
        let has_global_v6 = dual
            && (self.networks)().iter().any(|network| {
                matches!(
                    network.ip,
                    IpAddr::V6(ip)
                        if !ip.is_unicast_link_local()
                            && !ip.is_unique_local()
                            && !ip.is_loopback()
                )
            });
        let ipv6 = ipv6.filter(|_| has_global_v6);
        let seen4_fut = async {
            match ipv4 {
                Some(server) => bound.socket.stun(server).await,
                None => None,
            }
        };
        let seen6_fut = async {
            match ipv6 {
                Some(server) => bound.socket.stun(server).await,
                None => None,
            }
        };
        tokio::pin!(seen4_fut, seen6_fut);
        let (seen4, seen6) = tokio::select! {
            seen4 = &mut seen4_fut => (seen4, await_second_stun(seen4, seen6_fut).await),
            seen6 = &mut seen6_fut => (await_second_stun(seen6, seen4_fut).await, seen6),
        };
        let pair = [seen4, seen6];
        *kept = Some(Addresses {
            relay: server,
            until: tokio::time::Instant::now() + STUN_KEPT,
            pair,
        });
        pair.into_iter().flatten().collect()
    }
}

impl Bound {
    fn trim(&self) -> bool {
        let now = tokio::time::Instant::now();
        let keep = |_: &Vec<u8>, joined: &mut Arc<Joined>| {
            if joined.open() && joined.unused_for(now) >= UNUSED {
                joined.connection.close(VarInt::from_u32(0), b"");
            }
            joined.open()
        };
        #[cfg_attr(
            not(feature = "host"),
            expect(unused_mut, reason = "only a host takes connections")
        )]
        let mut busy = self.dialed.lock().is_ok_and(|mut dialed| {
            dialed.retain(keep);
            !dialed.is_empty()
        });
        #[cfg(feature = "host")]
        {
            busy |= self.arrived.lock().is_ok_and(|mut arrived| {
                arrived.retain(keep);
                !arrived.is_empty()
            });
        }
        if let Ok(mut dialing) = self.dialing.lock() {
            dialing.retain(|_, turn| Arc::strong_count(turn) > 1);
        }
        busy
    }
}

async fn await_second_stun(
    first: Option<SocketAddr>,
    second: impl Future<Output = Option<SocketAddr>>,
) -> Option<SocketAddr> {
    if first.is_some() {
        tokio::time::timeout(STUN_GRACE, second)
            .await
            .ok()
            .flatten()
    } else {
        second.await
    }
}

async fn sweep(peers: Weak<Peers>, own: Weak<Bound>) {
    let mut idle_since = None;
    loop {
        tokio::time::sleep(SWEEP).await;
        let Some(peers) = peers.upgrade() else {
            return;
        };
        let mut bound = peers.bound.lock().await;
        let Some(active) = bound
            .as_ref()
            .filter(|active| std::ptr::eq(Arc::as_ptr(active), own.as_ptr()))
        else {
            return;
        };
        let busy = active.trim();
        #[cfg(feature = "host")]
        let busy = busy
            || peers
                .expected
                .lock()
                .is_ok_and(|expected| !expected.is_empty());
        if busy {
            idle_since = None;
        } else if idle_since
            .get_or_insert_with(tokio::time::Instant::now)
            .elapsed()
            >= UNUSED
        {
            *bound = None;
            return;
        }
    }
}

#[cfg(feature = "host")]
pub(super) struct Expected {
    peers: Arc<Peers>,
    key: (Vec<u8>, Uuid),
    lane: oneshot::Receiver<Lane>,
}

#[cfg(feature = "host")]
impl Expected {
    pub(super) async fn meet(mut self, theirs: &[SocketAddr]) -> Option<Lane> {
        let bound = self.peers.bind().await.ok()?;
        let dual = bound.socket.local_addr().ok()?.is_ipv6();
        let joined = bound
            .arrived
            .lock()
            .ok()?
            .get(&self.key.0)
            .is_some_and(|joined| joined.open());
        let targets = punched(
            &usable(theirs, &(self.peers.networks)(), dual),
            ComputerSystem::this(),
        );
        let relay = async {
            if !targets.is_empty() || joined {
                tokio::time::sleep(RELAY_HEAD_START).await;
            }
            self.peers.wait_relay_route(self.key.1, &bound).await;
            std::future::pending::<()>().await;
        };
        let punch = async {
            if !joined && !targets.is_empty() {
                let until = tokio::time::Instant::now() + DIAL;
                while tokio::time::Instant::now() < until {
                    for address in &targets {
                        drop(bound.socket.send_to(*address, &[0]));
                    }
                    tokio::time::sleep(PUNCH_SPACING).await;
                }
            }
            std::future::pending::<()>().await;
        };
        let arrived = tokio::select! {
            lane = tokio::time::timeout(ARRIVAL, &mut self.lane) => lane.ok().and_then(std::result::Result::ok),
            () = punch => None,
            () = relay => None,
        };
        self.peers.release_unused_relay(self.key.1, &bound);
        arrived
    }
}

#[cfg(feature = "host")]
fn punched(usable: &[(SocketAddr, bool)], system: ComputerSystem) -> Vec<SocketAddr> {
    usable
        .iter()
        // Without local network access, a Mac loses a local device's packets if it sends first.
        .filter(|(_, own_network)| !own_network || system != ComputerSystem::Mac)
        .map(|(address, _)| *address)
        .collect()
}

#[cfg(feature = "host")]
impl Drop for Expected {
    fn drop(&mut self) {
        self.lane.close();
        if let Ok(mut expected) = self.peers.expected.lock()
            && expected
                .get(&self.key)
                .is_some_and(oneshot::Sender::is_closed)
        {
            expected.remove(&self.key);
        }
    }
}

#[cfg(feature = "host")]
async fn accept(peers: Weak<Peers>, bound: Weak<Bound>, endpoint: noq::Endpoint) {
    while let Some(incoming) = endpoint.accept().await {
        let expecting = peers
            .upgrade()
            .zip(bound.upgrade())
            .is_some_and(|(peers, socket)| {
                socket
                    .arrived
                    .lock()
                    .is_ok_and(|arrived| arrived.len() < MOST_CONNECTIONS)
                    && peers
                        .expected
                        .lock()
                        .is_ok_and(|expected| !expected.is_empty())
            });
        if !expecting {
            incoming.refuse();
            continue;
        }
        tokio::spawn(welcome(Weak::clone(&peers), Weak::clone(&bound), incoming));
    }
}

#[cfg(feature = "host")]
async fn welcome(peers: Weak<Peers>, bound: Weak<Bound>, incoming: noq::Incoming) {
    let from = incoming.remote_address();
    let Ok(Ok(connection)) = tokio::time::timeout(ARRIVAL, incoming).await else {
        return;
    };
    let Ok(key) = identity(&connection) else {
        connection.close(VarInt::from_u32(1), b"");
        return;
    };
    let joined = {
        let Some((peers, bound)) = peers.upgrade().zip(bound.upgrade()) else {
            return;
        };
        let expected = peers
            .expected
            .lock()
            .is_ok_and(|expected| expected.keys().any(|(device, _)| *device == key));
        if !expected {
            connection.close(VarInt::from_u32(1), b"");
            return;
        }
        let joined = Joined::new(connection.clone(), from);
        if let Ok(mut arrived) = bound.arrived.lock() {
            arrived.insert(key.clone(), Arc::clone(&joined));
        }
        joined
    };
    let handshakes = Arc::new(tokio::sync::Semaphore::new(MOST_HANDSHAKES));
    while let Ok((mut send, mut receive)) = connection.accept_bi().await {
        let Ok(permit) = Arc::clone(&handshakes).acquire_owned().await else {
            return;
        };
        let peers = Weak::clone(&peers);
        let key = key.clone();
        let joined = Arc::clone(&joined);
        tokio::spawn(async move {
            let _permit = permit;
            let mut pipe = [0; 16];
            if !matches!(
                tokio::time::timeout(ARRIVAL, receive.read_exact(&mut pipe)).await,
                Ok(Ok(()))
            ) {
                return;
            }
            let Some(peers) = peers.upgrade() else {
                return;
            };
            let waiting = peers
                .expected
                .lock()
                .ok()
                .and_then(|mut expected| expected.remove(&(key, Uuid::from_bytes(pipe))));
            let Some(waiting) = waiting else {
                drop(tokio::time::timeout(ARRIVAL, send.write_all(&[REFUSED])).await);
                return;
            };
            if matches!(
                tokio::time::timeout(ARRIVAL, send.write_all(&[TAKEN])).await,
                Ok(Ok(()))
            ) {
                let _taken = waiting.send(Lane::quic(send, receive, Use::new(&joined)));
            }
        });
    }
}

async fn first<T>(mut attempts: FuturesUnordered<impl Future<Output = Option<T>>>) -> Option<T> {
    while let Some(attempt) = attempts.next().await {
        if attempt.is_some() {
            return attempt;
        }
    }
    None
}

fn identity(connection: &noq::Connection) -> Result<Vec<u8>> {
    let certificates = connection
        .peer_identity()
        .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok());
    device_key(
        certificates
            .as_deref()
            .and_then(|certificates| certificates.first()),
    )
}

fn initial_suite() -> Result<rustls::quic::Suite> {
    cipher_suite::TLS13_AES_128_GCM_SHA256
        .tls13()
        .and_then(rustls::Tls13CipherSuite::quic_suite)
        .ok_or_else(|| invalid("The direct connection settings are not valid."))
}

fn transport() -> Arc<noq::TransportConfig> {
    let mut transport = noq::TransportConfig::default();
    transport.keep_alive_interval(Some(KEEP_ALIVE));
    transport.max_idle_timeout(noq::IdleTimeout::try_from(IDLE).ok());
    transport.max_concurrent_bidi_streams(VarInt::from_u32(MOST_STREAMS));
    transport.max_concurrent_uni_streams(VarInt::from_u32(0));
    transport.congestion_controller_factory(Arc::new(scream::Scream));
    transport.datagram_send_buffer_size(DATAGRAMS_WAITING);
    transport.datagram_receive_buffer_size(Some(DATAGRAMS_ARRIVING));
    let mut acks = noq::AckFrequencyConfig::default();
    acks.ack_eliciting_threshold(VarInt::from_u32(ACK_AFTER))
        .max_ack_delay(Some(ACK_DELAY));
    transport.ack_frequency_config(Some(acks));
    transport.enable_segmentation_offload(false);
    Arc::new(transport)
}

fn udp_socket() -> io::Result<std::net::UdpSocket> {
    let ports = || PORTS.chain([0]);
    let socket = ports()
        .find_map(|port| dual_stack(port).ok())
        .map(std::net::UdpSocket::from)
        .or_else(|| {
            ports().find_map(|port| std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).ok())
        })
        .ok_or_else(|| io::Error::from(io::ErrorKind::AddrNotAvailable))?;
    socket.set_nonblocking(true)?;
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Err(error) = kodosi_os::network::carry_as_screen_sharing(&socket) {
        tracing::warn!(%error, "the direct connection socket keeps the default traffic class");
    }
    Ok(socket)
}

fn dual_stack(port: u16) -> io::Result<socket2::Socket> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV6,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    socket.set_only_v6(false)?;
    socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())?;
    Ok(socket)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Network {
    ip: IpAddr,
    mask: IpAddr,
}

fn own_networks() -> Vec<Network> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(if_addrs::Interface::is_oper_up)
        .filter(|interface| !interface.is_loopback())
        .filter_map(|interface| match interface.addr {
            if_addrs::IfAddr::V4(address) if !address.ip.is_link_local() => Some(Network {
                ip: IpAddr::V4(address.ip),
                mask: IpAddr::V4(address.netmask),
            }),
            if_addrs::IfAddr::V6(address)
                if !address.ip.is_unicast_link_local() && !address.ip.is_unspecified() =>
            {
                Some(Network {
                    ip: IpAddr::V6(address.ip),
                    mask: IpAddr::V6(address.netmask),
                })
            }
            _ => None,
        })
        .collect()
}

fn same_network(network: &Network, ip: IpAddr) -> bool {
    match (network.ip, network.mask, ip) {
        (IpAddr::V4(own), IpAddr::V4(mask), IpAddr::V4(other)) => {
            own.to_bits() & mask.to_bits() == other.to_bits() & mask.to_bits()
        }
        (IpAddr::V6(own), IpAddr::V6(mask), IpAddr::V6(other)) => {
            own.to_bits() & mask.to_bits() == other.to_bits() & mask.to_bits()
        }
        _ => false,
    }
}

fn is_lan(ip: IpAddr, networks: &[Network]) -> bool {
    let ip = ip.to_canonical();
    networks.iter().any(|network| same_network(network, ip))
}

fn usable(theirs: &[SocketAddr], networks: &[Network], dual: bool) -> Vec<(SocketAddr, bool)> {
    let mut usable = theirs
        .iter()
        .map(|address| SocketAddr::new(address.ip().to_canonical(), address.port()))
        .filter(|address| address.port() != 0 && (dual || address.is_ipv4()))
        .filter_map(|address| {
            let lan = is_lan(address.ip(), networks);
            let worth = match address.ip() {
                IpAddr::V4(ip) => {
                    !(ip.is_unspecified()
                        || ip.is_link_local()
                        || ip.is_multicast()
                        || ip.is_broadcast())
                        && (lan || !(ip.is_private() || ip.is_loopback()))
                }
                IpAddr::V6(ip) => {
                    !(ip.is_unspecified() || ip.is_unicast_link_local() || ip.is_multicast())
                        && (lan || !(ip.is_unique_local() || ip.is_loopback()))
                }
            };
            worth.then_some((address, lan))
        })
        .collect::<Vec<_>>();
    usable.sort_by_key(|(address, lan)| (!lan, address.is_ipv4()));
    usable.dedup();
    usable
}

struct StunRequest<'a> {
    socket: &'a Demux,
    id: [u8; 12],
}

impl Drop for StunRequest<'_> {
    fn drop(&mut self) {
        if let Ok(mut asked) = self.socket.asked.lock() {
            asked.remove(&self.id);
        }
    }
}

#[derive(Debug)]
struct Demux {
    io: tokio::net::UdpSocket,
    state: UdpSocketState,
    dual: bool,
    asked: Locked<HashMap<[u8; 12], oneshot::Sender<SocketAddr>>>,
    relays: Locked<relay::Routes>,
    bound_notify: Notify,
    broken: AtomicBool,
    resets: AtomicU32,
    refusal_told: AtomicBool,
}

impl Demux {
    fn new(socket: std::net::UdpSocket) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            dual: socket.local_addr()?.is_ipv6(),
            state: UdpSocketState::new((&socket).into())?,
            io: tokio::net::UdpSocket::from_std(socket)?,
            asked: Locked::new(HashMap::new()),
            relays: Locked::new(relay::Routes::default()),
            bound_notify: Notify::new(),
            broken: AtomicBool::new(false),
            resets: AtomicU32::new(0),
            refusal_told: AtomicBool::new(false),
        }))
    }

    fn receiver(self: &Arc<Self>) -> Receiver {
        Receiver {
            socket: Arc::clone(self),
            pending: VecDeque::new(),
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.io.local_addr()
    }

    fn broken(&self) -> bool {
        self.broken.load(Ordering::Acquire)
    }

    fn send_to(&self, destination: SocketAddr, contents: &[u8]) -> io::Result<()> {
        let destination = match destination {
            SocketAddr::V4(address) if self.dual => {
                SocketAddr::new(IpAddr::V6(address.ip().to_ipv6_mapped()), address.port())
            }
            destination => destination,
        };
        self.try_send(&Transmit {
            destination,
            ecn: None,
            contents,
            segment_size: None,
            src_ip: None,
        })
    }

    async fn stun(&self, server: SocketAddr) -> Option<SocketAddr> {
        for _ in 0..2 {
            let mut id = [0; 12];
            aws_lc_rs::rand::fill(&mut id).ok()?;
            let (sender, answer) = oneshot::channel();
            self.asked.lock().ok()?.insert(id, sender);
            let pending = StunRequest { socket: self, id };
            if let Err(error) = self.send_to(server, &stun_request(id)) {
                drop(pending);
                if error.kind() == io::ErrorKind::WouldBlock {
                    if tokio::time::timeout(STUN_WAIT, self.io.writable())
                        .await
                        .is_err()
                    {
                        return None;
                    }
                    continue;
                }
                if matches!(
                    error.kind(),
                    io::ErrorKind::NetworkUnreachable
                        | io::ErrorKind::HostUnreachable
                        | io::ErrorKind::AddrNotAvailable
                ) {
                    return None;
                }
                continue;
            }
            let answered = tokio::time::timeout(STUN_WAIT, answer).await;
            if let Ok(Ok(address)) = answered {
                return Some(address);
            }
        }
        None
    }

    fn relayed(&self, packet: &mut [u8], details: &mut RecvMeta) -> Option<usize> {
        let (handed, consumed, newly_bound) =
            self.relays
                .lock()
                .ok()?
                .unwrap(packet, details.addr, details.stride);
        if newly_bound {
            self.bound_notify.notify_waiters();
        }
        let (stand_in, length, stride) = handed?;
        details.addr = stand_in;
        details.len = length;
        details.stride = stride;
        details.ecn = None;
        Some(consumed)
    }

    fn accept_stun(&self, datagram: &[u8]) {
        if let Some((id, address)) = stun_answer(datagram)
            && let Some(asked) = self
                .asked
                .lock()
                .ok()
                .and_then(|mut asked| asked.remove(&id))
        {
            let _sent = asked.send(address);
        }
    }

    fn try_send(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        let sent = self.send_as_routed(transmit);
        if let Err(error) = &sent
            && kodosi_os::network::refused_on_local_network(error)
            && !self.refusal_told.swap(true, Ordering::Relaxed)
        {
            tracing::warn!(
                "macOS does not let Kodosi send to a device on this network before that device sends to it. Turn on Kodosi in System Settings, Privacy & Security, Local Network."
            );
        }
        sent
    }

    fn send_as_routed(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        if !relay::is_stand_in(transmit.destination) {
            return self.io.try_io(Interest::WRITABLE, || {
                self.state.try_send((&self.io).into(), transmit)
            });
        }
        let Some((server, header)) = self
            .relays
            .lock()
            .ok()
            .and_then(|routes| routes.wrap(transmit.destination))
        else {
            return Ok(());
        };
        let packet = relay::wrapped(header, transmit.contents, transmit.segment_size);
        let destination = match server {
            SocketAddr::V4(address) if self.dual => {
                SocketAddr::new(IpAddr::V6(address.ip().to_ipv6_mapped()), address.port())
            }
            server => server,
        };
        let wrapped = Transmit {
            destination,
            ecn: None,
            contents: &packet,
            segment_size: relay::wrapped_segment(transmit.segment_size),
            src_ip: None,
        };
        self.io.try_io(Interest::WRITABLE, || {
            self.state.try_send((&self.io).into(), &wrapped)
        })
    }
}

#[derive(Debug)]
struct Receiver {
    socket: Arc<Demux>,
    pending: VecDeque<(RecvMeta, Vec<u8>)>,
}

impl Receiver {
    fn forward(&mut self, bufs: &mut [io::IoSliceMut<'_>], meta: &mut [RecvMeta]) -> usize {
        let mut kept = 0;
        for i in 0..meta.len() {
            let original = meta[i];
            let packet = &mut bufs[i][..original.len];
            let mut consumed = original.len;
            if matches!(packet.first(), Some(&(relay::DATA | relay::BOUND))) {
                let Some(end) = self.socket.relayed(packet, &mut meta[i]) else {
                    continue;
                };
                consumed = end;
            } else if original.len == original.stride
                && packet.first().is_none_or(|first| first & 0x40 == 0)
            {
                // STUN responses lack the QUIC fixed bit. Bit greasing is disabled.
                self.socket.accept_stun(packet);
                continue;
            }
            let queued = !self.pending.is_empty();
            if queued {
                self.pending
                    .push_back((meta[i], packet[..meta[i].len].to_vec()));
            }
            while consumed < original.len {
                let tail = &mut packet[consumed..];
                let mut details = original;
                let Some(end) = self.socket.relayed(tail, &mut details) else {
                    break;
                };
                self.pending
                    .push_back((details, tail[..details.len].to_vec()));
                consumed += end;
            }
            if !queued {
                if kept != i {
                    bufs.swap(kept, i);
                    meta.swap(kept, i);
                }
                kept += 1;
            }
        }
        kept
    }

    fn drain(&mut self, bufs: &mut [io::IoSliceMut<'_>], meta: &mut [RecvMeta]) -> usize {
        let mut count = 0;
        while count < bufs.len() {
            let Some((details, packet)) = self.pending.pop_front() else {
                break;
            };
            if let Some(dest) = bufs[count].get_mut(..details.len) {
                dest.copy_from_slice(&packet);
                meta[count] = details;
                count += 1;
            }
        }
        count
    }
}

impl AsyncUdpSocket for Receiver {
    fn create_sender(&self) -> Pin<Box<dyn UdpSender>> {
        Box::pin(Sender {
            socket: Arc::clone(&self.socket),
            writable: None,
        })
    }

    fn poll_recv(
        &mut self,
        cx: &mut Context<'_>,
        bufs: &mut [io::IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let limit = bufs.len().min(meta.len());
        if limit == 0 {
            return Poll::Ready(Ok(0));
        }
        let bufs = &mut bufs[..limit];
        let meta = &mut meta[..limit];
        if !self.pending.is_empty() {
            let count = self.drain(bufs, meta);
            if count > 0 {
                return Poll::Ready(Ok(count));
            }
        }
        loop {
            let shared = &self.socket;
            ready!(shared.io.poll_recv_ready(cx))?;
            let read = shared.io.try_io(Interest::READABLE, || {
                shared.state.recv((&shared.io).into(), bufs, meta)
            });
            match read {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Ok(0) => return Poll::Ready(Ok(0)),
                Ok(count) => {
                    shared.resets.store(0, Ordering::Relaxed);
                    let kept = self.forward(&mut bufs[..count], &mut meta[..count]);
                    if kept > 0 {
                        let extra = self.drain(&mut bufs[kept..], &mut meta[kept..]);
                        return Poll::Ready(Ok(kept + extra));
                    }
                }
                // noq retries at once on ConnectionReset and closes the endpoint on other errors.
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {
                    if shared.resets.fetch_add(1, Ordering::Relaxed) < MOST_RESETS {
                        return Poll::Ready(Err(error));
                    }
                    shared.broken.store(true, Ordering::Release);
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::NotConnected, error)));
                }
                Err(error) => {
                    shared.broken.store(true, Ordering::Release);
                    return Poll::Ready(Err(error));
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    fn max_receive_segments(&self) -> NonZeroUsize {
        self.socket.state.gro_segments()
    }

    fn may_fragment(&self) -> bool {
        self.socket.state.may_fragment()
    }
}

/// Tokio wakes only the last task that polled a socket's readiness directly.
struct Sender {
    socket: Arc<Demux>,
    writable: Option<Pin<Box<dyn Future<Output = io::Result<()>> + Send + Sync>>>,
}

impl fmt::Debug for Sender {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Sender").finish_non_exhaustive()
    }
}

impl UdpSender for Sender {
    fn poll_send(
        mut self: Pin<&mut Self>,
        transmit: &Transmit<'_>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            if let Some(writable) = this.writable.as_mut() {
                let ready = ready!(writable.as_mut().poll(cx));
                this.writable = None;
                ready?;
            }
            match this.socket.try_send(transmit) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    let shared = Arc::clone(&this.socket);
                    this.writable = Some(Box::pin(async move { shared.io.writable().await }));
                }
                Err(_) | Ok(()) => return Poll::Ready(Ok(())),
            }
        }
    }

    fn max_transmit_segments(&self) -> NonZeroUsize {
        self.socket.state.max_gso_segments()
    }
}

fn stun_request(id: [u8; 12]) -> [u8; 20] {
    let mut request = [0; 20];
    request[1] = 0x01;
    request[4..8].copy_from_slice(&STUN_COOKIE);
    request[8..].copy_from_slice(&id);
    request
}

fn stun_answer(datagram: &[u8]) -> Option<([u8; 12], SocketAddr)> {
    if datagram.get(..2)? != [0x01, 0x01] || datagram.get(4..8)? != STUN_COOKIE {
        return None;
    }
    let id: [u8; 12] = datagram.get(8..20)?.try_into().ok()?;
    let length = usize::from(u16::from_be_bytes(datagram.get(2..4)?.try_into().ok()?));
    let mut attributes = datagram.get(20..20 + length)?;
    while attributes.len() >= 4 {
        let kind = u16::from_be_bytes([attributes[0], attributes[1]]);
        let size = usize::from(u16::from_be_bytes([attributes[2], attributes[3]]));
        let value = attributes.get(4..4 + size)?;
        if kind == 0x0020 && size >= 8 {
            let port = u16::from_be_bytes([value[2], value[3]]) ^ 0x2112;
            let ip = match (value[1], size) {
                (0x01, 8) => {
                    let mut octets: [u8; 4] = value[4..8].try_into().ok()?;
                    for (octet, key) in octets.iter_mut().zip(STUN_COOKIE) {
                        *octet ^= key;
                    }
                    IpAddr::V4(Ipv4Addr::from(octets))
                }
                (0x02, 20) => {
                    let mut octets: [u8; 16] = value[4..20].try_into().ok()?;
                    for (octet, key) in octets.iter_mut().zip(STUN_COOKIE.iter().chain(&id)) {
                        *octet ^= key;
                    }
                    IpAddr::V6(Ipv6Addr::from(octets))
                }
                _ => return None,
            };
            return Some((id, SocketAddr::new(ip, port)));
        }
        attributes = attributes
            .get(4 + size.next_multiple_of(4)..)
            .unwrap_or_default();
    }
    None
}
