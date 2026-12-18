use std::{
    io::{Read as _, Write as _},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use super::{link, route, wire::Frame};
use crate::network::{Error, Result, invalid, untrusted};
use bytes::Bytes;
use rustls::{
    ClientConfig, ClientConnection, Connection, DigitallySignedStruct, HandshakeKind,
    SignatureScheme,
    client::{
        AlwaysResolvesClientRawPublicKeys, Resumption,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{
        CryptoProvider, WebPkiSupportedAlgorithms, aws_lc_rs as provider,
        verify_tls13_signature_with_raw_key,
    },
    pki_types::{
        CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, SubjectPublicKeyInfoDer,
        UnixTime,
    },
    sign::CertifiedKey,
    version::TLS13,
};
#[cfg(any(feature = "host", test))]
use rustls::{
    DistinguishedName, ServerConfig, ServerConnection,
    server::{
        AlwaysResolvesServerRawPublicKeys, ServerSessionMemoryCache,
        danger::{ClientCertVerified, ClientCertVerifier},
    },
};
use tokio::sync::mpsc;

const HANDSHAKE: Duration = Duration::from_secs(10);
const MESSAGE_BYTES: usize = 64 * 1024 - link::PIPE_ID - route::DATA_HEADER;
const MAX_RECEIVED_BYTES: usize = 128 * 1024;
const KEY_FRAMES: u64 = 1 << 24;
const KEY_AGE: Duration = Duration::from_hours(1);
const DEVICE_KEY_BYTES: usize = 1952;
const RESUMABLE_HOSTS: usize = 256;
#[cfg(any(feature = "host", test))]
const RESUMABLE_VIEWS: usize = 1024;

pub(super) trait Transport: Send {
    fn send<'a>(
        &self,
        bytes: &'a mut Option<Vec<u8>>,
    ) -> impl Future<Output = Result<()>> + Send + use<'a, Self>;
    fn receive(&mut self) -> impl Future<Output = Result<Option<Bytes>>> + Send;
}

pub(super) const INCOMING_BYTES: usize = 16 * 1024 * 1024;

pub(super) struct Delivery {
    frames: mpsc::UnboundedSender<Result<Bytes>>,
    waiting: Arc<AtomicUsize>,
}

pub(super) struct Inbox {
    frames: mpsc::UnboundedReceiver<Result<Bytes>>,
    waiting: Arc<AtomicUsize>,
}

// The device pipe and the ordered route each have their own byte budget.
// Dropping the sole sender drains admitted frames before reporting EOF.
pub(super) fn inbox() -> (Delivery, Inbox) {
    let (send, receive) = mpsc::unbounded_channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    (
        Delivery {
            frames: send,
            waiting: Arc::clone(&waiting),
        },
        Inbox {
            frames: receive,
            waiting,
        },
    )
}

impl Delivery {
    pub(super) fn push(&mut self, bytes: Bytes, optional: bool) -> Result<bool> {
        if self.waiting.load(Ordering::Acquire) + bytes.len() > INCOMING_BYTES {
            return if optional {
                Ok(false)
            } else {
                Err(Error::Closed)
            };
        }
        self.waiting.fetch_add(bytes.len(), Ordering::AcqRel);
        self.frames.send(Ok(bytes)).map_err(|_| Error::Closed)?;
        Ok(true)
    }

    pub(super) fn fail(self, error: Error) {
        drop(self.frames.send(Err(error)));
    }
}

impl Inbox {
    pub(super) async fn receive(&mut self) -> Result<Option<Bytes>> {
        let next = self.frames.recv().await.transpose()?;
        if let Some(bytes) = &next {
            self.waiting.fetch_sub(bytes.len(), Ordering::AcqRel);
        }
        Ok(next)
    }
}

pub(super) struct Channel<T> {
    transport: T,
    tls: Connection,
    plain: bytes::BytesMut,
    pending_wire: Option<Vec<u8>>,
    closed: bool,
    frames: u64,
    keyed: tokio::time::Instant,
}

pub(crate) struct ChannelKeys {
    public: Vec<u8>,
    client: Arc<ClientConfig>,
    #[cfg(any(feature = "host", test))]
    server: Arc<ServerConfig>,
    direct_client: Arc<ClientConfig>,
    #[cfg(feature = "host")]
    direct_server: Arc<ServerConfig>,
}

impl ChannelKeys {
    pub(crate) fn new(signing_pkcs8: &[u8], signing_public: &[u8]) -> Result<Self> {
        let provider = provider();
        let own = certified(&provider, signing_pkcs8)?;
        #[cfg(any(feature = "host", test))]
        let server = server_config(&provider, Arc::clone(&own), channel_protocols())?;
        #[cfg(feature = "host")]
        let direct_server = server_config(&provider, Arc::clone(&own), vec![direct_protocol()])?;
        let client = client_config(&provider, Arc::clone(&own), channel_protocols())?;
        let direct_client = client_config(&provider, own, vec![direct_protocol()])?;
        Ok(Self {
            public: signing_public.to_vec(),
            client: Arc::new(client),
            #[cfg(any(feature = "host", test))]
            server: Arc::new(server),
            direct_client: Arc::new(direct_client),
            #[cfg(feature = "host")]
            direct_server: Arc::new(direct_server),
        })
    }

    pub(crate) fn belongs_to(&self, signing_public: &[u8]) -> bool {
        self.public == signing_public
    }

    pub(super) fn direct_client(&self) -> Arc<ClientConfig> {
        Arc::clone(&self.direct_client)
    }

    #[cfg(feature = "host")]
    pub(super) fn direct_server(&self) -> Arc<ServerConfig> {
        Arc::clone(&self.direct_server)
    }
}

fn client_config(
    provider: &Arc<CryptoProvider>,
    own: Arc<CertifiedKey>,
    protocols: Vec<Vec<u8>>,
) -> Result<ClientConfig> {
    let mut client = ClientConfig::builder_with_provider(Arc::clone(provider))
        .with_protocol_versions(&[&TLS13])
        .map_err(tls)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(DeviceKey {
            algorithms: provider.signature_verification_algorithms,
        }))
        .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(own)));
    client.resumption = Resumption::in_memory_sessions(RESUMABLE_HOSTS);
    client.enable_sni = false;
    client.alpn_protocols = protocols;
    Ok(client)
}

pub(super) fn device_key(presented: Option<&CertificateDer<'_>>) -> Result<Vec<u8>> {
    let info = presented
        .ok_or_else(|| Error::Trust(text!("The other device did not prove its key.")))?
        .as_ref();
    if info.len() <= DEVICE_KEY_BYTES {
        return Err(untrusted("The other device key is not valid."));
    }
    Ok(info[info.len() - DEVICE_KEY_BYTES..].to_vec())
}

impl<T: Transport> Channel<T> {
    pub(super) async fn connect(
        transport: T,
        keys: &ChannelKeys,
        host_device: &str,
        host_key: &[u8],
    ) -> Result<Self> {
        let name = ServerName::try_from(format!("{host_device}.kodosi.invalid"))
            .map_err(|_| invalid("The hosting device identity is not valid."))?;
        let tls = ClientConnection::new(Arc::clone(&keys.client), name).map_err(tls)?;
        let channel = Self::establish(transport, Connection::Client(tls)).await?;
        if channel.peer_key()? != host_key {
            return Err(Error::Trust(text!(
                "The hosting device key is not the approved key."
            )));
        }
        Ok(channel)
    }

    #[cfg(any(feature = "host", test))]
    pub(super) async fn accept(transport: T, keys: &ChannelKeys) -> Result<Self> {
        let tls = ServerConnection::new(Arc::clone(&keys.server)).map_err(tls)?;
        Self::establish(transport, Connection::Server(tls)).await
    }

    pub(super) fn resumed(&self) -> bool {
        self.tls.handshake_kind() == Some(HandshakeKind::Resumed)
    }

    pub(super) fn version(&self) -> Result<u32> {
        if self.tls.alpn_protocol() == Some(channel_protocol().as_slice()) {
            Ok(crate::protocol::CHANNEL_VERSION)
        } else {
            Err(Error::ChannelVersion { peer_newer: false })
        }
    }

    async fn establish(transport: T, mut tls: Connection) -> Result<Self> {
        tls.set_buffer_limit(None);
        let mut channel = Self {
            transport,
            tls,
            plain: bytes::BytesMut::new(),
            pending_wire: None,
            closed: false,
            frames: 0,
            keyed: tokio::time::Instant::now(),
        };
        tokio::time::timeout(HANDSHAKE, channel.handshake())
            .await
            .map_err(|_| Error::Closed)??;
        Ok(channel)
    }

    async fn handshake(&mut self) -> Result<()> {
        loop {
            self.flush().await?;
            let resumed_host = matches!(self.tls, Connection::Server(_)) && self.resumed();
            if !self.tls.is_handshaking() || resumed_host {
                return Ok(());
            }
            let message = self.transport.receive().await?.ok_or(Error::Closed)?;
            self.absorb(&message)?;
        }
    }

    pub(super) fn peer_key(&self) -> Result<Vec<u8>> {
        device_key(
            self.tls
                .peer_certificates()
                .and_then(<[CertificateDer<'_>]>::first),
        )
    }

    pub(super) async fn send(&mut self, frame: &Frame) -> Result<usize> {
        self.send_encoded(frame.encode()?).await
    }

    pub(super) async fn send_encoded(&mut self, encoded: Vec<u8>) -> Result<usize> {
        self.flush().await?;
        let size = self.queue(encoded)?;
        self.flush().await?;
        Ok(size)
    }

    pub(super) fn queue(&mut self, encoded: Vec<u8>) -> Result<usize> {
        self.frames += 1;
        if self.frames >= KEY_FRAMES || self.keyed.elapsed() >= KEY_AGE {
            self.tls.refresh_traffic_keys().map_err(tls)?;
            self.frames = 0;
            self.keyed = tokio::time::Instant::now();
        }
        self.tls
            .writer()
            .write_all(&encoded)
            .map_err(|_| Error::Closed)?;
        Ok(encoded.len())
    }

    pub(super) async fn receive(&mut self) -> Result<Option<(Frame, usize)>> {
        loop {
            self.flush().await?;
            if let Some(frame) = Frame::take(&mut self.plain)? {
                return Ok(Some(frame));
            }
            if self.closed {
                return Ok(None);
            }
            let Some(message) = self.transport.receive().await? else {
                return Ok(None);
            };
            self.absorb(&message)?;
        }
    }

    pub(super) async fn close(mut self) {
        self.tls.send_close_notify();
        let _outcome = tokio::time::timeout(Duration::from_secs(2), self.flush()).await;
    }

    fn absorb(&mut self, mut bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_RECEIVED_BYTES {
            return Err(invalid("Terminal channel message exceeds its bound."));
        }
        while !bytes.is_empty() {
            if self.tls.read_tls(&mut bytes).map_err(|_| Error::Closed)? == 0 {
                return Err(invalid("Terminal channel data could not be read."));
            }
            let state = self.tls.process_new_packets().map_err(tls)?;
            let available = state.plaintext_bytes_to_read();
            if available > 0 {
                let start = self.plain.len();
                self.plain.resize(start + available, 0);
                self.tls
                    .reader()
                    .read_exact(&mut self.plain[start..])
                    .map_err(|_| Error::Closed)?;
            }
            self.closed |= state.peer_has_closed();
        }
        Ok(())
    }

    pub(super) async fn flush(&mut self) -> Result<()> {
        loop {
            if self.pending_wire.is_none() {
                if !self.tls.wants_write() {
                    return Ok(());
                }
                let mut wire = Vec::new();
                while self.tls.wants_write() && wire.len() < MESSAGE_BYTES {
                    self.tls
                        .write_tls(&mut Message(&mut wire))
                        .map_err(|_| Error::Closed)?;
                }
                self.pending_wire = Some(wire);
            }
            self.transport.send(&mut self.pending_wire).await?;
        }
    }

    #[cfg(feature = "host")]
    pub(super) async fn flush_or_receive(&mut self) -> Result<Option<Frame>> {
        use futures_util::FutureExt as _;

        loop {
            if let Some(sent) = self.flush().now_or_never() {
                return sent.map(|()| None);
            }
            if let Some((frame, _)) = Frame::take(&mut self.plain)? {
                return Ok(Some(frame));
            }
            if self.closed {
                return Err(Error::Closed);
            }
            tokio::select! {
                biased;
                sent = self.transport.send(&mut self.pending_wire) => sent?,
                incoming = self.transport.receive() => self.absorb(&incoming?.ok_or(Error::Closed)?)?,
            }
        }
    }
}

struct Message<'a>(&'a mut Vec<u8>);

impl std::io::Write for Message<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let taken = bytes.len().min(MESSAGE_BYTES.saturating_sub(self.0.len()));
        if self.0.is_empty() && taken >= 16 * 1024 {
            self.0.reserve(MESSAGE_BYTES);
        }
        self.0.extend_from_slice(&bytes[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: vec![provider::kx_group::X25519MLKEM768],
        cipher_suites: vec![provider::cipher_suite::TLS13_AES_256_GCM_SHA384],
        ..provider::default_provider()
    })
}

#[cfg(any(feature = "host", test))]
fn server_config(
    provider: &Arc<CryptoProvider>,
    own: Arc<CertifiedKey>,
    protocols: Vec<Vec<u8>>,
) -> Result<ServerConfig> {
    let mut server = ServerConfig::builder_with_provider(Arc::clone(provider))
        .with_protocol_versions(&[&TLS13])
        .map_err(tls)?
        .with_client_cert_verifier(Arc::new(DeviceKey {
            algorithms: provider.signature_verification_algorithms,
        }))
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(own)));
    server.session_storage = ServerSessionMemoryCache::new(RESUMABLE_VIEWS);
    server.send_tls13_tickets = 2;
    server.send_half_rtt_data = true;
    server.alpn_protocols = protocols;
    Ok(server)
}

fn channel_protocol() -> Vec<u8> {
    format!("kodosi-channel/{}", crate::protocol::CHANNEL_VERSION).into_bytes()
}

fn direct_protocol() -> Vec<u8> {
    format!("kodosi-direct/{}", crate::protocol::CHANNEL_VERSION).into_bytes()
}

fn channel_protocols() -> Vec<Vec<u8>> {
    (1..=crate::protocol::CHANNEL_VERSION)
        .rev()
        .map(|version| format!("kodosi-channel/{version}").into_bytes())
        .collect()
}

fn certified(provider: &CryptoProvider, signing_pkcs8: &[u8]) -> Result<Arc<CertifiedKey>> {
    let key = provider
        .key_provider
        .load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            signing_pkcs8.to_vec(),
        )))
        .map_err(|_| invalid("Stored device signing key is invalid."))?;
    let info = key
        .public_key()
        .ok_or_else(|| invalid("Stored device signing key is invalid."))?
        .as_ref()
        .to_vec();
    Ok(Arc::new(CertifiedKey::new(
        vec![CertificateDer::from(info)],
        key,
    )))
}

fn tls(error: rustls::Error) -> Error {
    match error {
        rustls::Error::General(reason) => untrusted(reason),
        rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented => {
            Error::Trust(text!("The other device did not prove its key."))
        }
        _ => Error::Closed,
    }
}

#[derive(Debug)]
struct DeviceKey {
    algorithms: WebPkiSupportedAlgorithms,
}

impl DeviceKey {
    fn signature(
        &self,
        message: &[u8],
        presented: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature_with_raw_key(
            message,
            &SubjectPublicKeyInfoDer::from(presented.as_ref()),
            signature,
            &self.algorithms,
        )
    }
}

impl ServerCertVerifier for DeviceKey {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 is not used.".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.signature(message, cert, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ML_DSA_65]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

#[cfg(any(feature = "host", test))]
impl ClientCertVerifier for DeviceKey {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 is not used.".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.signature(message, cert, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ML_DSA_65]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    use tokio::sync::mpsc;

    pub(in crate::network::terminal_connections) fn noise(length: usize) -> Vec<u8> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        Vec::from_fn(length, |_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            state.to_be_bytes()[0]
        })
    }

    pub(in crate::network::terminal_connections) fn stand_in_snapshot(length: usize) -> Vec<u8> {
        let mut snapshot = ghostty_vt::Terminal::new(80, 24, ghostty_vt::TerminalPolicy::default())
            .and_then(|mut terminal| {
                terminal.visible_snapshot(crate::terminal::snapshot_limits(u64::MAX))
            })
            .expect("snapshot");
        snapshot.truncate(length);
        snapshot.extend(noise(length - snapshot.len()));
        snapshot
    }

    use super::*;
    use crate::identity::keys::DeviceKeys;

    pub(in crate::network::terminal_connections) struct Pipe {
        pub(in crate::network::terminal_connections) outgoing: mpsc::Sender<Vec<u8>>,
        pub(in crate::network::terminal_connections) incoming: mpsc::Receiver<Vec<u8>>,
        pub(in crate::network::terminal_connections) change: Option<fn(&mut Vec<u8>)>,
    }

    #[cfg(feature = "host")]
    impl Channel<Pipe> {
        pub(in crate::network::terminal_connections) fn writer(&self) -> mpsc::Sender<Vec<u8>> {
            self.transport.outgoing.clone()
        }
    }

    impl Transport for Pipe {
        fn send<'a>(
            &self,
            bytes: &'a mut Option<Vec<u8>>,
        ) -> impl Future<Output = Result<()>> + Send + use<'a> {
            let outgoing = self.outgoing.clone();
            let change = self.change;
            async move {
                let permit = outgoing.reserve().await.map_err(|_| Error::Closed)?;
                if let Some(mut payload) = bytes.take() {
                    if let Some(change) = change {
                        change(&mut payload);
                    }
                    permit.send(payload);
                }
                Ok(())
            }
        }

        async fn receive(&mut self) -> Result<Option<Bytes>> {
            Ok(self.incoming.recv().await.map(Bytes::from))
        }
    }

    #[test]
    fn a_short_record_keeps_only_a_small_allocation_and_a_large_one_is_bounded() {
        let mut wire = Vec::new();
        Message(&mut wire).write_all(&[0; 86]).unwrap();
        assert!(wire.capacity() < 256);
        let mut wire = Vec::new();
        let written = Message(&mut wire)
            .write(&vec![0; MESSAGE_BYTES + 1])
            .unwrap();
        assert_eq!((written, wire.len()), (MESSAGE_BYTES, MESSAGE_BYTES));
    }

    pub(in crate::network::terminal_connections) fn pipes() -> (Pipe, Pipe) {
        let (left, right_incoming) = mpsc::channel(64);
        let (right, left_incoming) = mpsc::channel(64);
        (
            Pipe {
                outgoing: left,
                incoming: left_incoming,
                change: None,
            },
            Pipe {
                outgoing: right,
                incoming: right_incoming,
                change: None,
            },
        )
    }

    pub(in crate::network::terminal_connections) fn channel_keys(keys: &DeviceKeys) -> ChannelKeys {
        ChannelKeys::new(keys.signing_pkcs8(), keys.signing_public()).unwrap()
    }

    #[cfg(feature = "host")]
    #[test]
    fn quic_initial_protection_does_not_expand_the_traffic_suites() {
        let keys = channel_keys(&DeviceKeys::generate().unwrap());
        for config in [
            keys.client.crypto_provider(),
            keys.server.crypto_provider(),
            keys.direct_client.crypto_provider(),
            keys.direct_server.crypto_provider(),
        ] {
            assert_eq!(
                config.cipher_suites,
                [provider::cipher_suite::TLS13_AES_256_GCM_SHA384]
            );
        }
        // Exercise both constructors before handing the configurations to noq,
        // which assumes neither can fail when it opens a connection.
        rustls::quic::ClientConnection::new(
            keys.direct_client(),
            rustls::quic::Version::V1,
            ServerName::try_from("host.kodosi.invalid").unwrap(),
            Vec::new(),
        )
        .unwrap();
        rustls::quic::ServerConnection::new(
            keys.direct_server(),
            rustls::quic::Version::V1,
            Vec::new(),
        )
        .unwrap();
    }

    pub(in crate::network::terminal_connections) async fn pair(
        host: &DeviceKeys,
        viewer: &DeviceKeys,
    ) -> (Channel<Pipe>, Channel<Pipe>) {
        join(
            &channel_keys(host),
            &channel_keys(viewer),
            host.signing_public(),
        )
        .await
    }

    async fn join(
        host: &ChannelKeys,
        viewer: &ChannelKeys,
        host_key: &[u8],
    ) -> (Channel<Pipe>, Channel<Pipe>) {
        let (near, far) = pipes();
        let (accepted, connected) = tokio::join!(
            Channel::accept(far, host),
            Channel::connect(near, viewer, "host-device", host_key),
        );
        (connected.unwrap(), accepted.unwrap())
    }

    #[tokio::test]
    async fn a_second_channel_of_two_devices_resumes_and_the_host_sends_before_the_viewer_ends_the_handshake()
     {
        let (host, viewer) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let (host_keys, viewer_keys) = (channel_keys(&host), channel_keys(&viewer));
        let (mut near, mut far) = join(&host_keys, &viewer_keys, host.signing_public()).await;
        assert!(!near.resumed() && !far.resumed());
        far.send(&Frame::Refresh).await.unwrap();
        assert!(matches!(
            near.receive().await,
            Ok(Some((Frame::Refresh, _)))
        ));
        drop((near, far));

        let (near, far) = pipes();
        let accepting = Channel::accept(far, &host_keys);
        let connecting = Channel::connect(near, &viewer_keys, "host-device", host.signing_public());
        tokio::pin!(accepting, connecting);
        let mut hosted = tokio::select! {
            accepted = &mut accepting => accepted.unwrap(),
            _ = &mut connecting => panic!("the viewer ended the handshake first"),
        };
        assert!(hosted.resumed());
        assert_eq!(hosted.peer_key().unwrap(), viewer.signing_public());
        hosted.send(&Frame::Ack { received: 9 }).await.unwrap();
        let mut view = connecting.await.unwrap();
        assert!(view.resumed());
        assert_eq!(view.peer_key().unwrap(), host.signing_public());
        assert!(matches!(
            view.receive().await,
            Ok(Some((Frame::Ack { received: 9 }, _)))
        ));
        view.send(&Frame::Refresh).await.unwrap();
        assert!(matches!(
            hosted.receive().await,
            Ok(Some((Frame::Refresh, _)))
        ));

        let other = channel_keys(&DeviceKeys::generate().unwrap());
        let (near, far) = pipes();
        let (accepted, connected) = tokio::join!(
            Channel::accept(far, &other),
            Channel::connect(near, &viewer_keys, "host-device", host.signing_public()),
        );
        assert!(matches!(connected, Err(Error::Trust(_))));
        drop(accepted);
    }

    #[tokio::test]
    async fn two_devices_prove_their_keys_and_exchange_frames_in_order() {
        let (host, viewer) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let (mut near, mut far) = pair(&host, &viewer).await;
        assert_eq!(far.peer_key().unwrap(), viewer.signing_public());
        assert_eq!(near.peer_key().unwrap(), host.signing_public());

        near.send(&Frame::Input {
            offset: 0,
            heartbeat: 0,
            bytes: Bytes::from_static(b"ls\r"),
        })
        .await
        .unwrap();
        near.send(&Frame::Refresh).await.unwrap();
        assert!(matches!(
            far.receive().await.unwrap(),
            Some((Frame::Input { offset: 0, .. }, 64))
        ));
        assert!(matches!(
            far.receive().await.unwrap(),
            Some((Frame::Refresh, 64))
        ));

        let large = Frame::Keyframe {
            next_sequence: 9,
            more: false,
            part: Bytes::from(vec![7; 30_000]),
        };
        let sent = far.send(&large).await.unwrap();
        let Some((Frame::Keyframe { part, .. }, received)) = near.receive().await.unwrap() else {
            panic!("keyframe");
        };
        assert_eq!((part.len(), received), (30_000, sent));

        far.close().await;
        assert!(near.receive().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_large_frame_goes_in_messages_that_the_other_device_takes() {
        let (host, viewer) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let (host_keys, viewer_keys) = (channel_keys(&host), channel_keys(&viewer));
        let (mut near, mut far) = pipes();
        let bounded: fn(&mut Vec<u8>) = |message| assert!(message.len() <= MESSAGE_BYTES);
        near.change = Some(bounded);
        far.change = Some(bounded);
        let (accepted, connected) = tokio::join!(
            Channel::accept(far, &host_keys),
            Channel::connect(near, &viewer_keys, "host-device", host.signing_public()),
        );
        let (mut view, mut hosted) = (connected.unwrap(), accepted.unwrap());
        let value = serde_json::json!({"data": "a".repeat(400_000)});
        hosted
            .send(&Frame::ControlValue {
                request_id: uuid::Uuid::nil(),
                value: value.clone(),
            })
            .await
            .unwrap();
        let Some((
            Frame::ControlValue {
                value: received, ..
            },
            _,
        )) = view.receive().await.unwrap()
        else {
            panic!("the value");
        };
        assert_eq!(received, value);
    }

    fn channel_keys_of_version(keys: &DeviceKeys, version: u32) -> ChannelKeys {
        let keys = channel_keys(keys);
        let protocol = format!("kodosi-channel/{version}").into_bytes();
        let mut client = (*keys.client).clone();
        client.alpn_protocols = vec![protocol.clone()];
        let mut server = (*keys.server).clone();
        server.alpn_protocols = vec![protocol];
        ChannelKeys {
            client: Arc::new(client),
            server: Arc::new(server),
            ..keys
        }
    }

    #[tokio::test]
    async fn an_older_peer_meets_this_one_at_its_own_version_and_this_one_says_so() {
        let (host, viewer) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let older = crate::protocol::CHANNEL_VERSION - 1;
        let protocol = format!("kodosi-channel/{older}").into_bytes();
        let (view, hosted) = join(
            &channel_keys(&host),
            &channel_keys_of_version(&viewer, older),
            host.signing_public(),
        )
        .await;
        assert_eq!(hosted.tls.alpn_protocol(), Some(protocol.as_slice()));
        assert!(matches!(
            hosted.version(),
            Err(Error::ChannelVersion { peer_newer: false })
        ));
        drop(view);
        let (view, hosted) = join(
            &channel_keys_of_version(&host, older),
            &channel_keys(&viewer),
            host.signing_public(),
        )
        .await;
        assert_eq!(view.tls.alpn_protocol(), Some(protocol.as_slice()));
        assert!(matches!(
            view.version(),
            Err(Error::ChannelVersion { peer_newer: false })
        ));
        drop(hosted);
    }

    #[tokio::test]
    async fn a_viewer_refuses_a_host_that_has_another_key() {
        let (host, viewer, other) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let (host_keys, viewer_keys) = (channel_keys(&host), channel_keys(&viewer));
        let (near, far) = pipes();
        let (accepted, connected) = tokio::join!(
            Channel::accept(far, &host_keys),
            Channel::connect(near, &viewer_keys, "host-device", other.signing_public()),
        );
        assert!(matches!(connected, Err(Error::Trust(_))));
        drop(accepted);
    }

    #[tokio::test]
    async fn a_changed_message_ends_the_channel() {
        let (host, viewer) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let (mut near, mut far) = pair(&host, &viewer).await;
        near.transport.change = Some(|bytes| {
            let last = bytes.len() - 1;
            bytes[last] ^= 1;
        });
        near.send(&Frame::Refresh).await.unwrap();
        assert!(far.receive().await.is_err());
    }
}
