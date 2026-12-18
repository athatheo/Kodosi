use std::sync::atomic::{AtomicBool, AtomicUsize};

use super::*;
use crate::identity::keys::DeviceKeys;

struct Relay {
    to_peer: mpsc::UnboundedSender<Result<Vec<u8>>>,
    from_peer: mpsc::UnboundedReceiver<Result<Vec<u8>>>,
}

impl Transport for Relay {
    fn send<'a>(
        &self,
        bytes: &'a mut Option<Vec<u8>>,
    ) -> impl Future<Output = Result<()>> + Send + use<'a> {
        let to_peer = self.to_peer.clone();
        async move {
            bytes.take().map_or(Ok(()), |payload| {
                to_peer.send(Ok(payload)).map_err(|_| Error::Closed)
            })
        }
    }

    async fn receive(&mut self) -> Result<Option<Bytes>> {
        Ok(self.from_peer.recv().await.transpose()?.map(Bytes::from))
    }
}

type Service = mpsc::UnboundedSender<Result<Vec<u8>>>;

fn trial(sequence: u64, payload: &[u8]) -> Vec<u8> {
    let mut bytes = numbered(TRIAL, sequence);
    bytes.extend_from_slice(payload);
    bytes
}

async fn attach_host_lane(
    paths: &mut Paths,
    slots: usize,
) -> (
    mpsc::Sender<Vec<u8>>,
    mpsc::Receiver<Vec<u8>>,
    CancellationToken,
) {
    let (outgoing, sent) = mpsc::channel(slots);
    let (peer, incoming) = mpsc::channel(8);
    let stopped = CancellationToken::new();
    assert!(paths.attach(Lane::memory(outgoing, incoming, stopped.clone())));
    peer.send(numbered(RESUME, 0)).await.unwrap();
    assert!(paths.went_direct().await);
    (peer, sent, stopped)
}

fn routes() -> ((Route, Paths), (Route, Paths), Service) {
    let (to_host, from_viewer) = mpsc::unbounded_channel();
    let (to_viewer, from_host) = mpsc::unbounded_channel();
    let service = to_viewer.clone();
    let viewer = Route::new(
        Relay {
            to_peer: to_host,
            from_peer: from_host,
        },
        Role::Viewer,
    );
    let host = Route::new(
        Relay {
            to_peer: to_viewer,
            from_peer: from_viewer,
        },
        Role::Host,
    );
    (viewer, host, service)
}

struct Wire {
    cut: CancellationToken,
    silent: Arc<AtomicBool>,
    near_abandoned: CancellationToken,
    far_abandoned: CancellationToken,
}

fn lanes() -> (Lane, Lane, Wire) {
    let wire = Wire {
        cut: CancellationToken::new(),
        silent: Arc::new(AtomicBool::new(false)),
        near_abandoned: CancellationToken::new(),
        far_abandoned: CancellationToken::new(),
    };
    let (near_out, near_sent) = mpsc::channel(64);
    let (far_out, far_sent) = mpsc::channel(64);
    let (near_in, near_heard) = mpsc::channel(64);
    let (far_in, far_heard) = mpsc::channel(64);
    for (sent, heard) in [(near_sent, far_in), (far_sent, near_in)] {
        tokio::spawn(carry(
            sent,
            heard,
            wire.cut.clone(),
            Arc::clone(&wire.silent),
        ));
    }
    (
        Lane::memory(near_out, near_heard, wire.near_abandoned.clone()),
        Lane::memory(far_out, far_heard, wire.far_abandoned.clone()),
        wire,
    )
}

async fn carry(
    mut sent: mpsc::Receiver<Vec<u8>>,
    heard: mpsc::Sender<Vec<u8>>,
    cut: CancellationToken,
    silent: Arc<AtomicBool>,
) {
    loop {
        let message = tokio::select! {
            () = cut.cancelled() => return,
            message = sent.recv() => message,
        };
        let Some(message) = message else {
            if silent.load(Ordering::Acquire) {
                cut.cancelled().await;
            }
            return;
        };
        if !silent.load(Ordering::Acquire) && heard.send(message).await.is_err() {
            return;
        }
    }
}

async fn exchange(
    mut route: Route,
    name: char,
    count: usize,
    mut allowed: watch::Receiver<usize>,
    seen: Arc<AtomicUsize>,
) -> (Vec<String>, Route) {
    let (mut sent, mut received) = (0, Vec::new());
    while sent < count || received.len() < count {
        let may_send = sent < count && sent < *allowed.borrow();
        tokio::select! {
            message = route.receive(), if received.len() < count => {
                let message = message.unwrap().unwrap();
                received.push(str::from_utf8(&message).unwrap().to_owned());
                seen.fetch_add(1, Ordering::AcqRel);
            }
            () = std::future::ready(()), if may_send => {
                route.send(&mut Some(format!("{name}{sent}").into_bytes())).await.unwrap();
                sent += 1;
            }
            changed = allowed.changed(), if !may_send && sent < count => changed.unwrap(),
        }
    }
    (received, route)
}

async fn until_seen(seen: &[&Arc<AtomicUsize>], count: usize) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while seen.iter().any(|seen| seen.load(Ordering::Acquire) < count) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_ordered_record_keeps_its_buffer_when_the_route_removes_the_header() {
    let (peer, relay) = super::super::channel::tests::pipes();
    let (mut host, _paths) = Route::new(relay, Role::Host);
    let body = vec![42; 64 * 1024];
    let record = data(1, 0, &body);
    let start = record[record.len() - body.len()..].as_ptr().addr();
    peer.send(&mut Some(record)).await.unwrap();
    let received = host.receive().await.unwrap().unwrap();
    assert_eq!(received.as_ptr().addr(), start);
    assert_eq!(received, body);
}

#[tokio::test(start_paused = true)]
async fn replay_accepts_input_and_skips_newly_acknowledged_records_before_live_output() {
    let (mut peer, relay) = super::super::channel::tests::pipes();
    let writer = relay.outgoing.clone();
    let (mut host, _paths) = Route::new(relay, Role::Host);
    for sequence in 1..=4 {
        host.send(&mut Some(vec![sequence])).await.unwrap();
        assert_eq!(
            peer.receive().await.unwrap().unwrap(),
            data(u64::from(sequence), 0, &[sequence])
        );
    }

    let held = writer.reserve_many(writer.capacity() - 1).await.unwrap();
    peer.send(&mut Some(numbered(RESUME, 0))).await.unwrap();
    assert_eq!(peer.receive().await.unwrap().unwrap(), numbered(RESUME, 0));
    host.send(&mut Some(vec![5])).await.unwrap();
    peer.send(&mut Some(data(1, 3, b"\x03"))).await.unwrap();
    let input = tokio::time::timeout(LATE, host.receive())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(input.as_deref(), Some(b"\x03".as_slice()));
    drop(held);
    let mut next = peer.receive().await.unwrap().unwrap();
    for sequence in [1, 2] {
        if next == data(u64::from(sequence), 0, &[sequence]) {
            next = peer.receive().await.unwrap().unwrap();
        }
    }
    assert_eq!(next, data(4, 1, &[4]));
    assert_eq!(peer.receive().await.unwrap().unwrap(), data(5, 1, &[5]));
}

#[tokio::test(start_paused = true)]
async fn a_direct_path_lost_mid_replay_keeps_input_and_resumes_in_order_on_the_relay() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let (mut host, mut paths) = Route::new(pipe, Role::Host);
    host.send(&mut Some(vec![1])).await.unwrap();
    assert_eq!(relay.receive().await.unwrap().unwrap(), data(1, 0, &[1]));

    let (peer, stalled, _) = attach_host_lane(&mut paths, 1).await;
    peer.send(data(1, 0, b"key")).await.unwrap();
    let input = tokio::time::timeout(LATE, host.receive())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(input.unwrap(), "key");
    host.send(&mut Some(vec![2])).await.unwrap();
    drop(stalled);
    assert_eq!(relay.receive().await.unwrap().unwrap(), numbered(RESUME, 1));
    relay.send(&mut Some(numbered(RESUME, 0))).await.unwrap();
    assert_eq!(relay.receive().await.unwrap().unwrap(), data(1, 1, &[1]));
    assert_eq!(relay.receive().await.unwrap().unwrap(), data(2, 1, &[2]));
}

#[tokio::test(start_paused = true)]
async fn an_incomplete_or_empty_record_does_not_enter_the_receive_queue() {
    let record = data(1, 0, b"z");
    for len in 0..record.len() {
        let (peer, relay) = super::super::channel::tests::pipes();
        let (mut host, _paths) = Route::new(relay, Role::Host);
        peer.send(&mut Some(record[..len].to_vec())).await.unwrap();
        assert!(host.receive().await.is_err());
        assert!(host.receive().await.unwrap().is_none());
    }
}

#[tokio::test(start_paused = true)]
async fn a_full_relay_keeps_delivering_input_and_resumes_the_same_record() {
    let (mut peer, relay) = super::super::channel::tests::pipes();
    let writer = relay.outgoing.clone();
    let held = writer.reserve_many(writer.capacity()).await.unwrap();
    let (mut host, _paths) = Route::new(relay, Role::Host);

    for index in 0..=SENDING {
        host.send(&mut Some(index.to_be_bytes().to_vec()))
            .await
            .unwrap();
    }
    peer.send(&mut Some(data(1, 0, b"\x03"))).await.unwrap();
    let key = tokio::time::timeout(LATE, host.receive())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(key.as_deref(), Some(&b"\x03"[..]));
    drop(held);
    for index in 0..=SENDING {
        let message = peer.receive().await.unwrap().unwrap();
        assert_eq!(
            message,
            data(index as u64 + 1, u64::from(index > 0), &index.to_be_bytes())
        );
    }
}

#[tokio::test]
async fn a_blocked_direct_write_does_not_hold_up_incoming_keystrokes() {
    let (_viewer, (mut host, mut paths), _service) = routes();
    let (peer, mut stalled, _) = attach_host_lane(&mut paths, 1).await;
    host.send(&mut Some(b"screen".to_vec())).await.unwrap();
    tokio::time::timeout(Duration::from_secs(1), async {
        while host.outgoing.capacity() < SENDING {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    peer.send(data(1, 0, b"key")).await.unwrap();
    let input = tokio::time::timeout(Duration::from_millis(500), host.receive())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(input.unwrap(), "key");
    assert_eq!(stalled.recv().await.unwrap(), numbered(RESUME, 0));
    assert_eq!(stalled.recv().await.unwrap(), data(1, 0, b"screen"));
    peer.send(data(2, 1, b"next")).await.unwrap();
    assert_eq!(host.receive().await.unwrap().unwrap(), "next");
}

#[tokio::test]
async fn each_message_arrives_once_and_in_order_while_the_route_moves_to_a_lane_and_back() {
    let ((viewer, mut viewer_paths), (host, host_paths), _service) = routes();
    let (near, far, wire) = lanes();
    let count = 400;
    let (allow, allowed) = watch::channel(100);
    let (viewer_seen, host_seen) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let viewing = tokio::spawn(exchange(
        viewer,
        'v',
        count,
        allowed.clone(),
        Arc::clone(&viewer_seen),
    ));
    let hosting = tokio::spawn(exchange(host, 'h', count, allowed, Arc::clone(&host_seen)));
    until_seen(&[&viewer_seen, &host_seen], 100).await;

    assert!(host_paths.attach(far));
    assert!(viewer_paths.attach(near));
    allow.send(200).unwrap();
    assert!(viewer_paths.went_direct().await);
    assert_eq!(*viewer_paths.path.borrow(), Path::Direct);
    until_seen(&[&viewer_seen, &host_seen], 200).await;

    allow.send(count).unwrap();
    until_seen(&[&viewer_seen, &host_seen], 250).await;
    wire.cut.cancel();
    let ((at_viewer, _viewer), (at_host, _host)) = (viewing.await.unwrap(), hosting.await.unwrap());
    assert_eq!(
        at_viewer,
        (0..count)
            .map(|index| format!("h{index}"))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        at_host,
        (0..count)
            .map(|index| format!("v{index}"))
            .collect::<Vec<_>>()
    );
    assert!(viewer_paths.back_on_relay().await);
}

#[tokio::test(start_paused = true)]
async fn a_silent_lane_recovers_on_a_live_relay_before_typing_is_late() {
    let ((mut viewer, mut viewer_paths), (mut host, mut host_paths), _service) = routes();
    let (near, far, wire) = lanes();
    host_paths.attach(far);
    viewer_paths.attach(near);
    assert!(viewer_paths.went_direct().await);
    assert_eq!(*viewer_paths.path.borrow(), Path::Direct);

    wire.silent.store(true, Ordering::Release);
    viewer.send(&mut Some(b"typed".to_vec())).await.unwrap();
    viewer.send(&mut Some(b"next".to_vec())).await.unwrap();
    tokio::time::timeout(LATE, async {
        assert_eq!(host.receive().await.unwrap().unwrap(), "typed");
        host.send(&mut Some(b"echoed".to_vec())).await.unwrap();
        assert_eq!(host.receive().await.unwrap().unwrap(), "next");
        assert_eq!(viewer.receive().await.unwrap().unwrap(), "echoed");
        assert!(viewer_paths.back_on_relay().await);
        assert!(host_paths.back_on_relay().await);
    })
    .await
    .unwrap();
    assert!(!viewer_paths.late.has_changed().unwrap());
    assert!(wire.near_abandoned.is_cancelled() && wire.far_abandoned.is_cancelled());
}

#[tokio::test(start_paused = true)]
async fn a_stuck_lane_write_does_not_prevent_recovery_or_replay_a_confirmed_record() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let (host, mut paths) = Route::new(pipe, Role::Host);
    let (_peer, _full, stopped) = attach_host_lane(&mut paths, 1).await;

    // The resume reply occupies the lane's only slot.
    host.send(&mut Some(b"one".to_vec())).await.unwrap();
    host.send(&mut Some(b"two".to_vec())).await.unwrap();
    let first = tokio::time::timeout(LATE, relay.receive()).await.unwrap();
    assert_eq!(first.unwrap().unwrap(), trial(1, b"one"));
    relay.send(&mut Some(numbered(RECEIPT, 1))).await.unwrap();
    assert_eq!(relay.receive().await.unwrap().unwrap(), numbered(RESUME, 0));
    relay.send(&mut Some(numbered(RESUME, 1))).await.unwrap();
    assert_eq!(relay.receive().await.unwrap().unwrap(), data(2, 0, b"two"));
    assert!(stopped.is_cancelled());
}

#[tokio::test(start_paused = true)]
async fn a_blocked_lane_acknowledgement_does_not_block_relay_input() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let (mut host, mut paths) = Route::new(pipe, Role::Host);
    let (peer, _full, _) = attach_host_lane(&mut paths, 1).await;
    peer.send(data(1, 0, b"key")).await.unwrap();
    assert_eq!(host.receive().await.unwrap().unwrap(), "key");

    // The lane's only slot still holds the resume reply when the ACK is due.
    tokio::time::sleep(ACK_AFTER * 2).await;
    relay.send(&mut Some(trial(1, b"key"))).await.unwrap();
    assert_eq!(
        relay.receive().await.unwrap().unwrap(),
        numbered(RECEIPT, 1)
    );
    relay.send(&mut Some(trial(2, b"next"))).await.unwrap();
    let next = tokio::time::timeout(LATE, host.receive()).await.unwrap();
    assert_eq!(next.unwrap().unwrap(), "next");
    assert_eq!(
        relay.receive().await.unwrap().unwrap(),
        numbered(RECEIPT, 2)
    );
    relay.send(&mut Some(numbered(RESUME, 0))).await.unwrap();
    let resumed = tokio::time::timeout(LATE, relay.receive()).await.unwrap();
    assert_eq!(resumed.unwrap().unwrap(), numbered(RESUME, 2));
}

#[tokio::test(start_paused = true)]
async fn a_backed_up_relay_does_not_delay_the_lane_or_mask_an_outage() {
    let (_relay, pipe) = super::super::channel::tests::pipes();
    let writer = pipe.outgoing.clone();
    let _held = writer.reserve_many(writer.capacity()).await.unwrap();
    let (mut host, mut paths) = Route::new(pipe, Role::Host);
    let (peer, mut sent, _) = attach_host_lane(&mut paths, 1).await;
    host.send(&mut Some(b"one".to_vec())).await.unwrap();
    tokio::time::sleep(LATE + ACK_AFTER).await;
    assert!(*paths.late.borrow());
    assert_eq!(sent.recv().await.unwrap(), numbered(RESUME, 0));
    assert_eq!(sent.recv().await.unwrap(), data(1, 0, b"one"));
    peer.send(data(1, 1, b"key")).await.unwrap();
    assert_eq!(host.receive().await.unwrap().unwrap(), "key");
    assert!(!*paths.late.borrow());
    assert_eq!(*paths.path.borrow(), Path::Direct);
}

#[tokio::test(start_paused = true)]
async fn a_trial_and_its_receipt_wait_for_relay_capacity_without_blocking_the_lane() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let writer = pipe.outgoing.clone();
    let held = writer.reserve_many(writer.capacity()).await.unwrap();
    let (mut host, mut paths) = Route::new(pipe, Role::Host);
    let (peer, mut sent, _) = attach_host_lane(&mut paths, 4).await;
    assert_eq!(sent.recv().await.unwrap(), numbered(RESUME, 0));
    host.send(&mut Some(b"one".to_vec())).await.unwrap();
    assert_eq!(sent.recv().await.unwrap(), data(1, 0, b"one"));
    tokio::time::sleep(Duration::from_millis(450)).await;
    peer.send(data(1, 0, b"input")).await.unwrap();
    assert_eq!(host.receive().await.unwrap().unwrap(), "input");
    drop(held);
    let copy = tokio::time::timeout(ACK_AFTER, relay.receive())
        .await
        .unwrap();
    assert_eq!(copy.unwrap().unwrap(), trial(1, b"one"));

    let held = writer.reserve_many(writer.capacity()).await.unwrap();
    relay.send(&mut Some(trial(1, b"input"))).await.unwrap();
    peer.send(data(2, 1, b"next")).await.unwrap();
    assert_eq!(host.receive().await.unwrap().unwrap(), "next");
    drop(held);
    let reply = tokio::time::timeout(ACK_AFTER, relay.receive())
        .await
        .unwrap();
    assert_eq!(reply.unwrap().unwrap(), numbered(RECEIPT, 1));
    assert_eq!(*paths.path.borrow(), Path::Direct);
}

#[tokio::test(start_paused = true)]
async fn an_echo_on_the_good_half_of_a_lane_cannot_confirm_a_key_that_only_the_relay_delivered() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let (mut host, mut paths) = Route::new(pipe, Role::Host);
    let (peer, mut sent, _) = attach_host_lane(&mut paths, 4).await;
    assert_eq!(sent.recv().await.unwrap(), numbered(RESUME, 0));
    relay.send(&mut Some(trial(1, b"x"))).await.unwrap();
    assert_eq!(host.receive().await.unwrap().unwrap(), "x");
    host.send(&mut Some(b"echo".to_vec())).await.unwrap();
    assert_eq!(sent.recv().await.unwrap(), data(1, 0, b"echo"));
    assert_eq!(
        relay.receive().await.unwrap().unwrap(),
        numbered(RECEIPT, 1)
    );

    // The relay can drop the receipt. A late original must still earn an ACK.
    peer.send(data(1, 0, b"x")).await.unwrap();
    assert_eq!(sent.recv().await.unwrap(), numbered(ACK, 1));
    peer.send(data(2, 1, b"y")).await.unwrap();
    assert_eq!(host.receive().await.unwrap().unwrap(), "y");
}

#[tokio::test(start_paused = true)]
async fn service_eof_resets_a_partial_lane_write_and_stays_a_clean_close() {
    let (relay, pipe) = super::super::channel::tests::pipes();
    let (mut host, mut paths) = Route::new(pipe, Role::Host);
    let (_peer, _full, stopped) = attach_host_lane(&mut paths, 1).await;
    host.send(&mut Some(b"output".to_vec())).await.unwrap();
    while host.outgoing.capacity() != SENDING {
        tokio::task::yield_now().await;
    }
    drop(relay);
    assert!(host.receive().await.unwrap().is_none());
    assert!(stopped.is_cancelled());
}

#[tokio::test(start_paused = true)]
async fn a_receipt_for_the_last_record_needs_no_resume_after_close() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let (host, mut paths) = Route::new(pipe, Role::Host);
    let (_peer, _blocked, stopped) = attach_host_lane(&mut paths, 1).await;
    host.send(&mut Some(b"last".to_vec())).await.unwrap();
    drop(host);
    let copy = relay.receive().await.unwrap().unwrap();
    assert_eq!(copy, trial(1, b"last"));
    relay.send(&mut Some(numbered(RECEIPT, 1))).await.unwrap();
    assert!(relay.receive().await.unwrap().is_none());
    assert!(stopped.is_cancelled());
}

#[tokio::test(start_paused = true)]
async fn output_crossing_a_lane_offer_can_be_confirmed_even_if_the_new_lane_goes_silent() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let writer = pipe.outgoing.clone();
    let held = writer.reserve_many(writer.capacity()).await.unwrap();
    let (mut viewer, mut paths) = Route::new(pipe, Role::Viewer);
    let (outgoing, mut sent) = mpsc::channel(8);
    let (peer, incoming) = mpsc::channel(8);
    assert!(paths.attach(Lane::memory(outgoing, incoming, CancellationToken::new())));
    assert_eq!(sent.recv().await.unwrap(), numbered(RESUME, 0));

    relay.send(&mut Some(data(1, 0, b"output"))).await.unwrap();
    assert_eq!(viewer.receive().await.unwrap().unwrap(), "output");
    tokio::time::sleep(ACK_AFTER * 2).await;
    peer.send(numbered(RESUME, 0)).await.unwrap();
    assert!(paths.went_direct().await);
    // The unsent relay ACK cannot suppress confirmation of the lane replay.
    peer.send(data(1, 0, b"output")).await.unwrap();
    let ack = tokio::time::timeout(LATE, sent.recv()).await.unwrap();
    assert_eq!(ack.unwrap(), numbered(ACK, 1));
    drop(held);
    relay.send(&mut Some(trial(1, b"output"))).await.unwrap();
    let receipt = tokio::time::timeout(LATE, relay.receive()).await.unwrap();
    assert_eq!(receipt.unwrap().unwrap(), numbered(RECEIPT, 1));
}

#[tokio::test(start_paused = true)]
async fn a_receipt_for_pre_upgrade_output_cannot_demote_the_new_lane() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let (host, mut paths) = Route::new(pipe, Role::Host);
    host.send(&mut Some(b"earlier".to_vec())).await.unwrap();
    assert_eq!(
        relay.receive().await.unwrap().unwrap(),
        data(1, 0, b"earlier")
    );

    let (_peer, mut sent, _) = attach_host_lane(&mut paths, 8).await;
    assert_eq!(sent.recv().await.unwrap(), numbered(RESUME, 0));
    assert_eq!(sent.recv().await.unwrap(), data(1, 0, b"earlier"));
    tokio::time::sleep(Duration::from_millis(720)).await;
    relay.send(&mut Some(numbered(ACK, 1))).await.unwrap();
    host.send(&mut Some(b"later".to_vec())).await.unwrap();
    assert_eq!(sent.recv().await.unwrap(), data(2, 0, b"later"));
    assert_eq!(*paths.path.borrow(), Path::Direct);
}

#[tokio::test(start_paused = true)]
async fn a_slow_lane_survives_a_slower_relay_and_a_late_receipt() {
    let (mut relay, pipe) = super::super::channel::tests::pipes();
    let (host, mut paths) = Route::new(pipe, Role::Host);
    let (peer, mut sent, _) = attach_host_lane(&mut paths, 8).await;
    assert_eq!(sent.recv().await.unwrap(), numbered(RESUME, 0));

    for n in 1..=2 {
        let start = tokio::time::Instant::now();
        host.send(&mut Some(b"key".to_vec())).await.unwrap();
        let record = sent.recv().await.unwrap();
        assert_eq!(record, data(n, 0, b"key"));
        assert_eq!(relay.receive().await.unwrap().unwrap(), trial(n, b"key"));
        if n == 2 {
            relay.send(&mut Some(numbered(RECEIPT, 1))).await.unwrap();
        }
        tokio::time::sleep_until(start + Duration::from_millis(1170)).await;
        peer.send(numbered(ACK, n)).await.unwrap();
    }
    host.send(&mut Some(b"still direct".to_vec()))
        .await
        .unwrap();
    assert_eq!(sent.recv().await.unwrap(), data(3, 0, b"still direct"));
    assert_eq!(*paths.path.borrow(), Path::Direct);
}

#[tokio::test]
async fn the_service_ends_the_route_by_its_relay_pipe_while_the_messages_go_straight() {
    let ((mut viewer, mut viewer_paths), (_host, host_paths), service) = routes();
    let (near, far, _wire) = lanes();
    host_paths.attach(far);
    viewer_paths.attach(near);
    assert!(viewer_paths.went_direct().await);
    service
        .send(Err(Error::Backend {
            status: 403,
            message: text!("This session is not shared with you."),
            limit: None,
        }))
        .unwrap();
    assert!(matches!(
        viewer.receive().await,
        Err(Error::Backend { status: 403, .. })
    ));
}

#[tokio::test]
async fn a_channel_keeps_its_session_while_its_route_moves() {
    use super::super::channel::{Channel, tests::channel_keys};
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let ((viewer, mut viewer_paths), (host, host_paths), _service) = routes();
    let (hosting, viewing) = (channel_keys(&host_keys), channel_keys(&viewer_keys));
    let (accepted, connected) = tokio::join!(
        Channel::accept(host, &hosting),
        Channel::connect(viewer, &viewing, "host-device", host_keys.signing_public()),
    );
    let (mut hosted, mut view) = (accepted.unwrap(), connected.unwrap());
    hosted.send(&Frame::Ack { received: 1 }).await.unwrap();
    assert!(matches!(
        view.receive().await,
        Ok(Some((Frame::Ack { received: 1 }, _)))
    ));

    let (near, far, _wire) = lanes();
    host_paths.attach(far);
    viewer_paths.attach(near);
    assert!(viewer_paths.went_direct().await);
    hosted.send(&Frame::Ack { received: 2 }).await.unwrap();
    assert!(matches!(
        view.receive().await,
        Ok(Some((Frame::Ack { received: 2 }, _)))
    ));
    view.send(&Frame::Refresh).await.unwrap();
    assert!(matches!(
        hosted.receive().await,
        Ok(Some((Frame::Refresh, _)))
    ));
}

#[cfg(feature = "host")]
#[tokio::test(start_paused = true)]
async fn a_viewer_offers_its_new_path_before_the_old_network_answers() {
    use super::super::channel::tests::channel_keys;

    let peers = Peers::on_loopback(Arc::new(channel_keys(&DeviceKeys::generate().unwrap())));
    let ((_, paths), _host, _service) = routes();
    let mut finder = Finder::viewer(
        Some(Arc::clone(&peers)),
        paths,
        (
            DeviceKeys::generate().unwrap().signing_public().to_vec(),
            Uuid::now_v7(),
            true,
        ),
        Arc::new(Link::default()),
    );
    assert!(matches!(finder.next().await, Some(Frame::PathOffer { .. })));
    peers.network_changed();
    assert!(matches!(
        tokio::time::timeout(ANSWER_WAIT, finder.next()).await,
        Ok(Some(Frame::PathOffer { .. }))
    ));
}

#[cfg(feature = "host")]
#[tokio::test]
async fn two_finders_take_a_view_straight_and_its_channel_goes_on_over_the_lane() {
    use super::super::channel::{Channel, tests::channel_keys};
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (hosting, viewing) = (
        Arc::new(channel_keys(&host_keys)),
        Arc::new(channel_keys(&viewer_keys)),
    );
    let ((viewer, mut viewer_paths), (host, host_paths), _service) = routes();
    let (accepted, connected) = tokio::join!(
        Channel::accept(host, &hosting),
        Channel::connect(viewer, &viewing, "host-device", host_keys.signing_public()),
    );
    let (mut hosted, mut view) = (accepted.unwrap(), connected.unwrap());
    let pipe = Uuid::now_v7();
    let mut viewer_finder = Finder::viewer(
        Some(Peers::on_loopback(viewing)),
        viewer_paths.clone(),
        (host_keys.signing_public().to_vec(), pipe, true),
        Arc::new(Link::default()),
    );
    let mut host_finder = Finder::host(
        Some(Peers::on_loopback(hosting)),
        host_paths,
        (viewer_keys.signing_public().to_vec(), pipe, true),
    );
    let straight = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            tokio::select! {
                () = async { viewer_paths.path.wait_for(|path| *path != Path::Relay).await.unwrap(); } => return,
                Some(frame) = viewer_finder.next() => {
                    view.send(&frame).await.unwrap();
                }
                Some(frame) = host_finder.next() => {
                    hosted.send(&frame).await.unwrap();
                }
                frame = hosted.receive() => host_finder.heard(frame.unwrap().unwrap().0),
                frame = view.receive() => {
                    viewer_finder.heard(Frame::PathAnswer { addresses: Vec::new() });
                    viewer_finder.heard(frame.unwrap().unwrap().0);
                }
            }
        }
    })
    .await;
    assert!(straight.is_ok());
    assert_eq!(*viewer_paths.path.borrow(), Path::Direct);

    hosted.send(&Frame::Ack { received: 7 }).await.unwrap();
    assert!(matches!(
        view.receive().await,
        Ok(Some((Frame::Ack { received: 7 }, _)))
    ));
    view.send(&Frame::Refresh).await.unwrap();
    assert!(matches!(
        hosted.receive().await,
        Ok(Some((Frame::Refresh, _)))
    ));
}

#[cfg(feature = "host")]
#[tokio::test]
async fn the_devices_of_two_people_meet_only_through_the_relay_and_trade_no_addresses() {
    use super::super::{
        channel::{Channel, tests::channel_keys},
        peers::tests::{granted, listening, relay_for_tests},
    };
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (hosting, viewing) = (
        Arc::new(channel_keys(&host_keys)),
        Arc::new(channel_keys(&viewer_keys)),
    );
    let ((viewer, mut viewer_paths), (host, host_paths), _service) = routes();
    let (accepted, connected) = tokio::join!(
        Channel::accept(host, &hosting),
        Channel::connect(viewer, &viewing, "host-device", host_keys.signing_public()),
    );
    let (mut hosted, mut view) = (accepted.unwrap(), connected.unwrap());
    let pipe = Uuid::now_v7();
    let (host_peers, viewer_peers) = (Peers::on_loopback(hosting), Peers::on_loopback(viewing));
    granted(&host_peers, &viewer_peers, relay_for_tests().await, pipe);
    let host_address = listening(&host_peers).await;
    let mut viewer_finder = Finder::viewer(
        Some(viewer_peers),
        viewer_paths.clone(),
        (host_keys.signing_public().to_vec(), pipe, false),
        Arc::new(Link::default()),
    );
    let mut host_finder = Finder::host(
        Some(host_peers),
        host_paths,
        (viewer_keys.signing_public().to_vec(), pipe, false),
    );
    let met = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            tokio::select! {
                () = async { viewer_paths.path.wait_for(|path| *path != Path::Relay).await.unwrap(); } => return,
                Some(frame) = viewer_finder.next() => {
                    assert!(matches!(&frame, Frame::PathOffer { addresses } if addresses.is_empty()));
                    view.send(&frame).await.unwrap();
                }
                Some(frame) = host_finder.next() => {
                    assert!(matches!(&frame, Frame::PathAnswer { addresses } if addresses.is_empty()));
                    hosted.send(&Frame::PathAnswer { addresses: vec![host_address] }).await.unwrap();
                }
                frame = hosted.receive() => host_finder.heard(frame.unwrap().unwrap().0),
                frame = view.receive() => viewer_finder.heard(frame.unwrap().unwrap().0),
            }
        }
    })
    .await;
    assert!(met.is_ok());
    assert_eq!(*viewer_paths.path.borrow(), Path::Forwarded);
    hosted.send(&Frame::Ack { received: 3 }).await.unwrap();
    assert!(matches!(
        view.receive().await,
        Ok(Some((Frame::Ack { received: 3 }, _)))
    ));
}
