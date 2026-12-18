#[cfg(feature = "host")]
use super::super::channel::tests::channel_keys;
use super::*;
#[cfg(feature = "host")]
use crate::identity::keys::DeviceKeys;

#[tokio::test]
async fn cancelling_address_discovery_releases_its_pending_reply() {
    let local = (Ipv4Addr::LOCALHOST, 0);
    let sink = std::net::UdpSocket::bind(local).unwrap();
    let socket = std::net::UdpSocket::bind(local).unwrap();
    socket.set_nonblocking(true).unwrap();
    let socket = Demux::new(socket).unwrap();
    socket.io.writable().await.unwrap();
    let mut lookup = Box::pin(socket.stun(sink.local_addr().unwrap()));
    assert!(futures_util::poll!(&mut lookup).is_pending());
    assert_eq!(socket.asked.lock().unwrap().len(), 1);
    drop(lookup);
    assert!(socket.asked.lock().unwrap().is_empty());
}

#[cfg(feature = "host")]
fn peers_of(keys: &DeviceKeys) -> Arc<Peers> {
    Peers::new(Arc::new(channel_keys(keys)))
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_late_address_from_the_old_network_cannot_replace_the_current_one() {
    let server = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let peers = peers_of(&DeviceKeys::generate().unwrap());
    peers.relay_at(Some(server.local_addr().unwrap().to_string()));
    let request = async |ip: Ipv4Addr| {
        let mut answer = [0; 32];
        let (_, from) = server.recv_from(&mut answer).await.unwrap();
        answer[..4].copy_from_slice(&[1, 1, 0, 12]);
        answer[20..26].copy_from_slice(&[0, 32, 0, 8, 0, 1]);
        answer[26..28].copy_from_slice(&(from.port() ^ 0x2112).to_be_bytes());
        answer[28..]
            .copy_from_slice(&(ip.to_bits() ^ u32::from_be_bytes(STUN_COOKIE)).to_be_bytes());
        (answer, from)
    };
    let first = Ipv4Addr::new(192, 0, 2, 1);
    let second = Ipv4Addr::new(192, 0, 2, 2);
    let old = peers.public_ipv4();
    tokio::pin!(old);
    let (late, previous) = tokio::select! {
        request = request(first) => request,
        result = &mut old => panic!("expected the first lookup to be in flight, got {result:?}"),
    };
    let mut changed = peers.changes();
    peers.network_changed();
    changed.changed().await.unwrap();
    let new = async { tokio::join!(peers.public_ipv4(), peers.public_ipv4()) };
    tokio::pin!(new);
    let (answer, current) = tokio::select! {
        request = request(second) => request,
        result = &mut new => panic!("expected a fresh lookup, got {result:?}"),
    };
    server.send_to(&answer, current).await.unwrap();
    assert_eq!(new.await, (Some(second), Some(second)));
    server.send_to(&late, previous).await.unwrap();
    let _ = old.await;
    assert_eq!(peers.public_ipv4().await, Some(second));
}

#[cfg(feature = "host")]
async fn on_this_computer(peers: &Arc<Peers>) -> Vec<(SocketAddr, bool)> {
    let port = peers
        .bind()
        .await
        .unwrap()
        .socket
        .local_addr()
        .unwrap()
        .port();
    vec![(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), true)]
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_viewer_reaches_the_host_that_expects_it_and_each_route_gets_its_own_lane() {
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, viewer) = (peers_of(&host_keys), peers_of(&viewer_keys));
    let address = on_this_computer(&host).await;
    let socket = viewer.bind().await.unwrap();
    for candidates in [address, Vec::new()] {
        let pipe = Uuid::now_v7();
        let cancelled = host.expect(viewer_keys.signing_public(), pipe);
        let expected = host.expect(viewer_keys.signing_public(), pipe);
        drop(cancelled);
        let (arrived, reached) = tokio::join!(
            expected.meet(&[]),
            socket.reach_at(host_keys.signing_public(), candidates, pipe),
        );
        let (mut arrived, mut reached) = (arrived.unwrap(), reached.unwrap());
        reached
            .queue(&[], Bytes::copy_from_slice(pipe.as_bytes()))
            .unwrap();
        assert!(matches!(reached.next().await, LaneEvent::Sent));
        assert_eq!(arrived.reader.recv().await.unwrap(), pipe.as_bytes());
        arrived.queue(&[], Bytes::from_static(b"back")).unwrap();
        assert!(matches!(arrived.next().await, LaneEvent::Sent));
        assert_eq!(reached.reader.recv().await.unwrap(), b"back");
    }
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_host_takes_no_stream_from_a_device_that_no_route_expects() {
    let (host_keys, viewer_keys, stranger_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, stranger) = (peers_of(&host_keys), peers_of(&stranger_keys));
    let pipe = Uuid::now_v7();
    let _expected = host.expect(viewer_keys.signing_public(), pipe);
    let address = on_this_computer(&host).await;
    assert!(
        stranger
            .bind()
            .await
            .unwrap()
            .reach_at(host_keys.signing_public(), address, pipe)
            .await
            .is_none()
    );
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_viewer_leaves_a_device_that_proves_another_key() {
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, viewer) = (peers_of(&host_keys), peers_of(&viewer_keys));
    let pipe = Uuid::now_v7();
    let _expected = host.expect(viewer_keys.signing_public(), pipe);
    let address = on_this_computer(&host).await;
    let elsewhere = DeviceKeys::generate().unwrap();
    assert!(
        viewer
            .bind()
            .await
            .unwrap()
            .reach_at(elsewhere.signing_public(), address, pipe)
            .await
            .is_none()
    );
}

#[cfg(feature = "host")]
pub(crate) fn granted(host: &Peers, viewer: &Peers, relay: SocketAddr, pipe: Uuid) {
    for (peers, slot) in [(host, 1), (viewer, 0)] {
        peers.relay_at(Some(relay.to_string()));
        peers.wanted(pipe);
        let (pipe, grant) = Grant::read(&serde_json::json!({
            "type": "relayed",
            "pipe": pipe,
            "allocation": "AQIDBAUGBw==",
            "slot": slot,
            "secret": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "now": 0,
        }))
        .unwrap();
        peers.relayed(pipe, grant);
    }
}

#[cfg(feature = "host")]
pub(crate) async fn relay_for_tests() -> SocketAddr {
    let socket = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        let mut slots = [None, None];
        let mut packet = [0; 2048];
        loop {
            let (size, from) = socket.recv_from(&mut packet).await.unwrap();
            match packet[0] {
                0x11 => {
                    slots[usize::from(packet[8])] = Some(from);
                    packet[0] = 0x12;
                    socket.send_to(&packet[..9], from).await.unwrap();
                }
                0x10 => {
                    let to = match slots {
                        [Some(first), second] if first == from => second,
                        [first, Some(second)] if second == from => first,
                        _ => None,
                    };
                    if let Some(to) = to {
                        socket.send_to(&packet[..size], to).await.unwrap();
                    }
                }
                _ => {}
            }
        }
    });
    address
}

#[cfg(feature = "host")]
#[tokio::test]
async fn devices_that_find_no_straight_path_meet_through_the_relay() {
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, viewer) = (peers_of(&host_keys), peers_of(&viewer_keys));
    let relay = relay_for_tests().await;
    let pipe = Uuid::now_v7();
    granted(&host, &viewer, relay, pipe);
    let expected = host.expect(viewer_keys.signing_public(), pipe);
    let (arrived, reached) = tokio::join!(
        expected.meet(&[]),
        viewer.reach(host_keys.signing_public(), &[], pipe),
    );
    let (mut arrived, mut reached) = (arrived.unwrap(), reached.unwrap());
    reached
        .queue(&[], Bytes::from_static(b"through the relay"))
        .unwrap();
    assert!(matches!(reached.next().await, LaneEvent::Sent));
    assert_eq!(arrived.reader.recv().await.unwrap(), b"through the relay");
    arrived.queue(&[], Bytes::from_static(b"back")).unwrap();
    assert!(matches!(arrived.next().await, LaneEvent::Sent));
    assert_eq!(reached.reader.recv().await.unwrap(), b"back");

    drop((arrived, reached));
    for peers in [&host, &viewer] {
        peers.forget_relayed(pipe);
    }
    let again = Uuid::now_v7();
    viewer.relayed(
        again,
        Grant::read(
            &serde_json::json!({"pipe": again, "allocation": "AQIDBAUGBw==",
        "slot": 0, "secret": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", "now": 0}),
        )
        .unwrap()
        .1,
    );
    assert!(viewer.grants.lock().unwrap().get(&again).is_none());
    granted(&host, &viewer, relay, again);
    let expected = host.expect(viewer_keys.signing_public(), again);
    let met = tokio::time::timeout(
        ARRIVAL,
        futures_util::future::join(
            expected.meet(&[]),
            viewer.reach(host_keys.signing_public(), &[], again),
        ),
    )
    .await
    .unwrap();
    assert!(met.0.is_some() && met.1.is_some());
}

#[cfg(feature = "host")]
pub(crate) async fn listening(peers: &Arc<Peers>) -> SocketAddr {
    on_this_computer(peers).await[0].0
}

#[test]
fn a_private_address_counts_only_on_a_network_of_this_computer() {
    let networks = [
        Network {
            ip: "192.168.1.25".parse().unwrap(),
            mask: "255.255.255.0".parse().unwrap(),
        },
        Network {
            ip: "2001:db8:1::5".parse().unwrap(),
            mask: "ffff:ffff:ffff:ffff::".parse().unwrap(),
        },
    ];
    let theirs = [
        "203.0.113.9:1",
        "192.168.1.30:1",
        "10.0.0.5:1",
        "169.254.1.1:1",
        "127.0.0.1:1",
        "192.168.1.31:0",
        "[fe80::1]:1",
        "[fd00::1]:1",
        "[2001:db8:2::9]:1",
        "[::ffff:192.168.1.32]:1",
    ]
    .map(|address| address.parse::<SocketAddr>().unwrap());
    let address = |text: &str| text.parse::<SocketAddr>().unwrap();
    assert_eq!(
        usable(&theirs, &networks, true),
        [
            (address("192.168.1.30:1"), true),
            (address("192.168.1.32:1"), true),
            (address("[2001:db8:2::9]:1"), false),
            (address("203.0.113.9:1"), false),
        ]
    );
    assert_eq!(
        usable(&theirs, &networks, false),
        [
            (address("192.168.1.30:1"), true),
            (address("192.168.1.32:1"), true),
            (address("203.0.113.9:1"), false),
        ]
    );
}

#[cfg(feature = "host")]
pub(in crate::network::terminal_connections) struct LocalLanes {
    pub(in crate::network::terminal_connections) host: Lane,
    pub(in crate::network::terminal_connections) viewer: Lane,
    _endpoints: [Arc<Peers>; 2],
}

#[cfg(feature = "host")]
pub(in crate::network::terminal_connections) async fn local_lanes() -> LocalLanes {
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, viewer) = (peers_of(&host_keys), peers_of(&viewer_keys));
    let address = on_this_computer(&host).await;
    let pipe = Uuid::now_v7();
    let socket = viewer.bind().await.unwrap();
    let (arrived, reached) = tokio::join!(
        host.expect(viewer_keys.signing_public(), pipe).meet(&[]),
        socket.reach_at(host_keys.signing_public(), address, pipe),
    );
    LocalLanes {
        host: arrived.unwrap(),
        viewer: reached.unwrap(),
        _endpoints: [host, viewer],
    }
}

#[cfg(feature = "host")]
#[tokio::test]
async fn video_frames_go_as_datagrams_once_the_viewer_takes_the_flow() {
    let lanes = local_lanes().await;
    let (document, mut heard) = mpsc::channel(16);
    let flow = super::super::media::Flow::start(&lanes.host.media().unwrap(), document).unwrap();
    let (frames, mut shown) = mpsc::channel(16);
    let view =
        super::super::media::receive(&lanes.viewer.media().unwrap(), flow.number, frames).unwrap();

    let mut frame = vec![stream::viewer::FRAME, 0, 0, 0, 1, 1, 0];
    frame.extend((0..20_000_u32).map(|byte| byte.to_be_bytes()[3]));
    let sent = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if flow.take(frame.clone()).is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(sent.is_ok(), "the viewer's greeting readies the flow");
    let arrived = tokio::time::timeout(Duration::from_secs(5), shown.recv()).await;
    assert_eq!(arrived.unwrap().unwrap(), frame);
    let rate = tokio::time::timeout(Duration::from_secs(5), heard.recv()).await;
    let rate = rate.unwrap().unwrap();
    assert_eq!(rate.first(), Some(&stream::viewer::JSON));
    assert!(String::from_utf8_lossy(&rate[1..]).contains("\"rate\""));

    let sound = stream::sound::Packet {
        stream: 42,
        number: 123,
        opus: Bytes::from_static(&[0xf4, 0xff, 0xfe]),
    }
    .for_listener(42);
    assert!(flow.take(sound.to_vec()).is_ok());
    let arrived = tokio::time::timeout(Duration::from_secs(5), shown.recv()).await;
    assert_eq!(arrived.unwrap().unwrap(), sound);

    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut next = vec![stream::viewer::FRAME, 0, 0, 0, 2, 0, 0];
    next.extend((0..5_000_u32).map(|byte| byte.to_be_bytes()[3]));
    assert!(flow.take(next.clone()).is_ok());
    let arrived = tokio::time::timeout(Duration::from_secs(5), shown.recv()).await;
    assert_eq!(arrived.unwrap().unwrap(), next);

    drop(view);
    let closed = tokio::time::timeout(Duration::from_secs(1), shown.recv()).await;
    assert!(
        matches!(closed, Ok(None)),
        "idle media receiver still holds the viewer"
    );
}
