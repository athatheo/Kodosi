use super::*;
use crate::network::{RemoteSession, TestRemoteRequest, test_remote_connection};

fn session() -> RemoteSession {
    RemoteSession {
        id: Uuid::now_v7(),
        incarnation_id: Uuid::now_v7(),
        name: "remote".to_owned(),
        owner_user_id: "owner".to_owned(),
        owner_name: "Owner".to_owned(),
        host_device_id: "host".to_owned(),
        host_name: "Host".to_owned(),
        project_id: None,
        project_name: None,
        shared_with: vec![],
        online: true,
        status: None,
        hidden: false,
        restored_from: None,
        marked_unread: false,
        dosi: false,
    }
}

const CELL: CellPixels = CellPixels {
    width: 8,
    height: 16,
};

fn checkpoint(rows: u16, cols: u16, bytes: &[u8]) -> Checkpoint {
    let mut terminal = ghostty_vt::Terminal::new(cols, rows, ghostty_vt::TerminalPolicy::default())
        .expect("real terminal");
    terminal
        .resize(cols, rows, CELL.width, CELL.height)
        .expect("host cells");
    terminal.write(bytes).expect("terminal output");
    let snapshot = terminal
        .snapshot(crate::terminal::snapshot_limits(u64::MAX))
        .expect("snapshot");
    Checkpoint::new(snapshot, false).expect("checkpoint")
}

async fn next_request(requests: &mut mpsc::Receiver<TestRemoteRequest>) -> TestRemoteRequest {
    tokio::time::timeout(Duration::from_secs(2), requests.recv())
        .await
        .expect("request timeout")
        .expect("request")
}

async fn start() -> (
    RemoteTerminal,
    Subscription,
    mpsc::Receiver<TestRemoteRequest>,
    mpsc::Sender<RemoteUpdate>,
    mpsc::Receiver<SessionChange>,
) {
    let (connection, mut requests, updates) = test_remote_connection(session());
    let (changes, receiver) = mpsc::channel(16);
    let terminal = RemoteTerminal::spawn(connection, changes);
    let subscription = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"initial"),
            next_sequence: 0,
        })
        .await
        .expect("initial cut");
    (
        terminal,
        subscription.await.expect("subscription"),
        requests,
        updates,
        receiver,
    )
}

async fn drain_updates(
    updates: &mpsc::Sender<RemoteUpdate>,
    changes: &mut mpsc::Receiver<SessionChange>,
) {
    updates
        .send(RemoteUpdate::Metadata(
            crate::terminal::TerminalMetadata::default(),
        ))
        .await
        .expect("barrier");
    let change = tokio::time::timeout(Duration::from_secs(2), changes.recv())
        .await
        .expect("barrier timeout")
        .expect("barrier change");
    assert!(matches!(change, SessionChange::Metadata { .. }));
}

#[tokio::test]
async fn initial_checkpoint_before_subscribe_fulfills_without_refresh() {
    let (connection, mut requests, updates) = test_remote_connection(session());
    let (changes, mut receiver) = mpsc::channel(16);
    let terminal = RemoteTerminal::spawn(connection, changes);
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"first"),
            next_sequence: 0,
        })
        .await
        .expect("initial checkpoint");
    updates
        .send(RemoteUpdate::Raw {
            sequence: 0,
            bytes: Bytes::from_static(b" tail"),
        })
        .await
        .expect("raw after checkpoint");
    drain_updates(&updates, &mut receiver).await;
    let mut subscription = terminal.subscribe().await.expect("subscription");
    assert_eq!(subscription.next_sequence, 0);
    assert!(
        requests.try_recv().is_err(),
        "subscribe must reuse cached initial checkpoint without requesting refresh"
    );
    let frame = tokio::time::timeout(Duration::from_secs(1), subscription.data.recv())
        .await
        .expect("replayed frame timeout")
        .expect("replayed frame");
    assert_eq!(frame.sequence, 0);
    assert_eq!(frame.bytes.as_ref(), b" tail");
    terminal.disconnect();
}

#[tokio::test]
async fn resize_after_initial_checkpoint_forces_fresh_capture() {
    let (connection, mut requests, updates) = test_remote_connection(session());
    let (changes, mut receiver) = mpsc::channel(16);
    let terminal = RemoteTerminal::spawn(connection, changes);
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"first"),
            next_sequence: 0,
        })
        .await
        .expect("initial checkpoint");
    updates
        .send(RemoteUpdate::Resize {
            rows: 8,
            cols: 40,
            cell: CellPixels {
                width: 9,
                height: 18,
            },
            at_sequence: 0,
        })
        .await
        .expect("resize invalidating cached checkpoint");
    drain_updates(&updates, &mut receiver).await;
    let pending = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(8, 40, b"resized"),
            next_sequence: 0,
        })
        .await
        .expect("fresh resized checkpoint");
    let subscription = pending.await.expect("subscription");
    assert_eq!(subscription.checkpoint.rows(), 8);
    assert_eq!(subscription.checkpoint.cols(), 40);
    terminal.disconnect();
}

#[tokio::test]
async fn a_remote_close_carries_the_hosts_final_sequence_even_when_output_is_missing() {
    let (_terminal, mut view, _requests, updates, _changes) = start().await;
    updates
        .send(RemoteUpdate::Ended(TerminalEnd {
            final_sequence: 3,
            reason: Text::plain("Exited."),
        }))
        .await
        .expect("host end");
    let Some(crate::terminal::Frame::Control(ControlFrame::Closed {
        reason,
        final_sequence,
    })) = view.recv().await.expect("close")
    else {
        panic!("missing close")
    };
    assert_eq!(final_sequence, 3);
    assert_eq!(reason.to_string(), "Exited. Some output is missing.");
}

#[tokio::test]
async fn raw_before_a_checkpoint_does_not_connect() {
    let (connection, mut requests, updates) = test_remote_connection(session());
    let (changes, _receiver) = mpsc::channel(16);
    let terminal = RemoteTerminal::spawn(connection, changes);
    let pending = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    updates
        .send(RemoteUpdate::Raw {
            sequence: 0,
            bytes: Bytes::from_static(b"old continuation"),
        })
        .await
        .expect("continuation");
    assert!(pending.await.is_err());
    assert!(terminal.is_closed());
    drop(terminal);
}

#[tokio::test]
async fn resync_gives_an_open_view_a_new_snapshot_without_closing_it() {
    let (terminal, mut view, _requests, updates, _changes) = start().await;
    updates
        .send(RemoteUpdate::Raw {
            sequence: 0,
            bytes: Bytes::from_static(b"before"),
        })
        .await
        .expect("output");
    updates.send(RemoteUpdate::Resync).await.expect("resync");
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"after the gap"),
            next_sequence: 40,
        })
        .await
        .expect("new cut");
    updates
        .send(RemoteUpdate::Raw {
            sequence: 40,
            bytes: Bytes::from_static(b"after"),
        })
        .await
        .expect("continuation");
    assert!(matches!(
        view.control.recv().await,
        Some(ControlFrame::Snapshot {
            next_sequence: 40,
            ..
        })
    ));
    assert_eq!(view.data.recv().await.expect("old output").sequence, 0);
    assert_eq!(view.data.recv().await.expect("new output").sequence, 40);
    assert!(!terminal.is_closed());
    terminal.disconnect();
}

async fn interrupted(changes: &mut mpsc::Receiver<SessionChange>, terminal: &RemoteTerminal) {
    let change = tokio::time::timeout(Duration::from_secs(1), changes.recv())
        .await
        .expect("interruption timeout")
        .expect("interruption");
    assert!(
        matches!(change, SessionChange::RemoteInterrupted { incarnation, instance_id, .. } if incarnation == terminal.incarnation_id && instance_id == terminal.instance_id)
    );
    assert!(terminal.is_interrupted() && !terminal.is_closed());
}

async fn reconnect(
    terminal: &RemoteTerminal,
) -> (
    mpsc::Receiver<TestRemoteRequest>,
    mpsc::Sender<RemoteUpdate>,
) {
    let (connection, requests, updates) = test_remote_connection(RemoteSession {
        incarnation_id: terminal.incarnation_id,
        ..session()
    });
    assert!(terminal.resume(connection));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"after the gap"),
            next_sequence: 70,
        })
        .await
        .expect("new cut");
    (requests, updates)
}

#[tokio::test(start_paused = true)]
async fn work_that_waits_too_long_for_the_link_is_refused_and_never_sent() {
    let (terminal, view, _requests, updates, mut changes) = start().await;
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    let typed =
        tokio::spawn(terminal.write_input(view.connection_id, Bytes::from_static(b"too late")));
    let asked =
        tokio::spawn(terminal.canvas(crate::canvas::CanvasRequest::Remove { keys: vec![] }));
    tokio::time::sleep(RECONNECT_WAIT + Duration::from_millis(200)).await;
    let refused = |result: Result<()>| result.expect_err("refused").to_string();
    let reconnecting = reconnecting().to_string();
    assert_eq!(refused(typed.await.expect("task")), reconnecting);
    assert_eq!(
        asked.await.expect("task").expect_err("refused").to_string(),
        reconnecting
    );
    assert_eq!(
        refused(
            terminal
                .write_input(view.connection_id, Bytes::from_static(b"still away"))
                .await
        ),
        reconnecting
    );
    let (mut requests, _updates) = reconnect(&terminal).await;
    let fresh =
        tokio::spawn(terminal.write_input(view.connection_id, Bytes::from_static(b"fresh")));
    loop {
        match next_request(&mut requests).await {
            TestRemoteRequest::Control {
                control: TerminalControl::Input { bytes },
                reply,
            } => {
                assert_eq!(bytes, b"fresh");
                reply.send(Ok(Value::Null)).expect("answer");
                break;
            }
            TestRemoteRequest::Control { reply, .. } => {
                reply.send(Ok(Value::Null)).expect("answer");
            }
            TestRemoteRequest::Checkpoint => {}
            _ => panic!("unexpected request"),
        }
    }
    assert!(fresh.await.expect("task").is_ok());
    terminal.disconnect();
}

#[tokio::test]
async fn a_new_connection_gives_an_open_view_a_snapshot_in_place() {
    let (terminal, mut view, _requests, updates, mut changes) = start().await;
    updates
        .send(RemoteUpdate::Raw {
            sequence: 0,
            bytes: Bytes::from_static(b"before"),
        })
        .await
        .expect("output");
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    let (connection, mut requests, updates) = test_remote_connection(RemoteSession {
        incarnation_id: terminal.incarnation_id,
        ..session()
    });
    assert!(terminal.resume(connection));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"after the gap"),
            next_sequence: 70,
        })
        .await
        .expect("new cut");
    updates
        .send(RemoteUpdate::Raw {
            sequence: 70,
            bytes: Bytes::from_static(b"after"),
        })
        .await
        .expect("continuation");
    assert!(matches!(
        view.control.recv().await,
        Some(ControlFrame::Snapshot {
            next_sequence: 70,
            ..
        })
    ));
    assert_eq!(view.data.recv().await.expect("old output").sequence, 0);
    assert_eq!(view.data.recv().await.expect("new output").sequence, 70);
    assert!(!terminal.is_interrupted());
    terminal
        .input(view.connection_id, Bytes::from_static(b"typed after"))
        .expect("input");
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Control { .. }
    ));
    terminal.disconnect();
}

#[tokio::test]
async fn input_that_waits_for_the_host_goes_out_as_one_ordered_control() {
    let (terminal, subscriber, mut requests, _updates, _changes) = start().await;
    terminal
        .input(subscriber.connection_id, Bytes::from_static(b"a"))
        .expect("first input");
    let first = match next_request(&mut requests).await {
        TestRemoteRequest::Control {
            control: TerminalControl::Input { bytes },
            reply,
        } => {
            assert_eq!(bytes, b"a");
            reply
        }
        _ => panic!("input expected"),
    };
    let second = terminal.write_input(subscriber.connection_id, Bytes::from_static(b"b"));
    let third = terminal.write_input(subscriber.connection_id, Bytes::from_static(b"c"));
    tokio::pin!(second, third);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut second)
            .await
            .is_err()
    );
    assert!(requests.try_recv().is_err());
    first.send(Ok(Value::Null)).expect("first result");
    match next_request(&mut requests).await {
        TestRemoteRequest::Control {
            control: TerminalControl::Input { bytes },
            reply,
        } => {
            assert_eq!(bytes, b"bc");
            reply.send(Ok(Value::Null)).expect("merged result");
        }
        _ => panic!("merged input expected"),
    }
    second.await.expect("second input confirmed");
    third.await.expect("third input confirmed");
    assert!(requests.try_recv().is_err());
    terminal.disconnect();
}

#[tokio::test]
async fn a_late_view_receives_fresh_checkpoint_and_contiguous_suffix_without_resetting_the_old_view()
 {
    let (terminal, mut original, mut requests, updates, _changes) = start().await;
    let late = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    for sequence in 0..3 {
        updates
            .send(RemoteUpdate::Raw {
                sequence,
                bytes: Bytes::from_static(b"x"),
            })
            .await
            .expect("raw");
        assert_eq!(
            original
                .data
                .recv()
                .await
                .expect("original continues")
                .sequence,
            sequence
        );
    }
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"x"),
            next_sequence: 1,
        })
        .await
        .expect("fresh but lagging capture");
    let mut late = late.await.expect("late subscriber");
    assert_eq!(late.next_sequence, 1);
    assert_eq!(late.data.recv().await.expect("replay1").sequence, 1);
    assert_eq!(late.data.recv().await.expect("replay2").sequence, 2);
    assert!(original.control.try_recv().is_err());
    updates
        .send(RemoteUpdate::Raw {
            sequence: 3,
            bytes: Bytes::from_static(b"y"),
        })
        .await
        .expect("raw");
    assert_eq!(
        original.data.recv().await.expect("original live").sequence,
        3
    );
    assert_eq!(late.data.recv().await.expect("late live").sequence, 3);
    terminal.disconnect();
}

#[test]
fn late_views_get_the_longest_contiguous_suffix_that_fits_both_queue_limits() {
    let write = Bytes::from(vec![b'x'; MAX_RAW_BYTES]);
    let count = DATA_CAPACITY + 3;
    for pattern in [
        &[1][..],
        &[MAX_RAW_BYTES],
        &[1, MAX_RAW_BYTES, 7],
        &[DATA_BYTES / DATA_CAPACITY],
    ] {
        let mut recent = Recent::default();
        let lengths: Vec<_> = pattern.iter().copied().cycle().take(count).collect();
        for (sequence, &length) in lengths.iter().enumerate() {
            recent.push(DataFrame {
                sequence: sequence as u64,
                bytes: write.slice(..length),
            });
        }
        let kept = recent.since(0);
        let start = count - kept.len();
        let bytes: usize = kept.iter().map(|frame| frame.bytes.len()).sum();
        assert!(kept.len() <= DATA_CAPACITY && bytes <= DATA_BYTES);
        assert!(kept.len() == DATA_CAPACITY || bytes + lengths[start - 1] > DATA_BYTES);
        for (expected, frame) in (start..count).zip(&kept) {
            assert_eq!(frame.sequence, expected as u64);
            assert_eq!(frame.bytes.len(), lengths[expected]);
        }
        for cut in [start - 1, start, count - 1, count] {
            assert_eq!(recent.reaches(cut as u64), cut >= start);
            assert_eq!(recent.since(cut as u64).len(), count - cut.max(start));
        }
    }
}

#[tokio::test]
async fn unknown_input_result_is_not_retried_and_makes_the_terminal_connect_again() {
    let (terminal, subscriber, mut requests, _updates, mut changes) = start().await;
    terminal
        .input(
            subscriber.connection_id,
            Bytes::from_static(b"never-replay"),
        )
        .expect("input");
    match next_request(&mut requests).await {
        TestRemoteRequest::Control { reply, .. } => {
            reply
                .send(Err(crate::network::Error::Closed))
                .expect("unknown result");
        }
        _ => panic!("input expected"),
    }
    interrupted(&mut changes, &terminal).await;
    assert!(requests.try_recv().is_err());
    terminal.disconnect();
}

#[tokio::test]
async fn disconnect_does_not_wait_behind_an_in_flight_control_or_full_queue() {
    let (terminal, subscriber, mut requests, _updates, mut changes) = start().await;
    terminal
        .input(subscriber.connection_id, Bytes::from_static(b"pending"))
        .expect("input");
    let _unconfirmed = next_request(&mut requests).await;
    for _ in 0..256 {
        drop(terminal.input(subscriber.connection_id, Bytes::from_static(b"queued")));
    }
    terminal.disconnect();
    assert!(terminal.is_closed());
    assert!(
        tokio::time::timeout(Duration::from_secs(1), changes.recv())
            .await
            .expect("timely closure")
            .is_some()
    );
}

#[tokio::test]
async fn a_hidden_terminal_pauses_keeps_its_view_and_sends_what_was_typed_when_it_resumes() {
    let (terminal, mut view, _requests, _updates, mut changes) = start().await;
    terminal.show(false);
    let change = tokio::time::timeout(Duration::from_secs(1), changes.recv())
        .await
        .expect("pause timeout")
        .expect("pause");
    assert!(
        matches!(change, SessionChange::RemotePaused { instance_id, .. } if instance_id == terminal.instance_id)
    );
    assert!(terminal.is_interrupted() && !terminal.is_closed());
    assert!(view.control.try_recv().is_err());
    terminal.show(true);
    terminal
        .input(
            view.connection_id,
            Bytes::from_static(b"typed while it resumes"),
        )
        .expect("input waits");
    let (connection, mut requests, updates) = test_remote_connection(RemoteSession {
        incarnation_id: terminal.incarnation_id,
        ..session()
    });
    assert!(terminal.resume(connection));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"after the pause"),
            next_sequence: 9,
        })
        .await
        .expect("new cut");
    assert!(matches!(
        view.control.recv().await,
        Some(ControlFrame::Snapshot {
            next_sequence: 9,
            ..
        })
    ));
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Control { .. }
    ));
    terminal.disconnect();
}
