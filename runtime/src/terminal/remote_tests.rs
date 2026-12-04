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
async fn live_resize_does_not_satisfy_pending_capture_or_late_subscription() {
    let (terminal, mut original, mut requests, updates, _changes) = start().await;
    let late = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    let capture = terminal.checkpoint(original.connection_id);
    updates
        .send(RemoteUpdate::Resize {
            rows: 6,
            cols: 30,
            cell: CELL,
            at_sequence: 0,
        })
        .await
        .expect("live resize");
    assert!(matches!(
        original.control.recv().await,
        Some(ControlFrame::Resize {
            rows: 6,
            cols: 30,
            cell: CELL,
            at_sequence: 0
        })
    ));
    tokio::pin!(late, capture);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut late)
            .await
            .is_err()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut capture)
            .await
            .is_err()
    );
    assert!(requests.try_recv().is_err());
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(6, 30, b"fresh capture"),
            next_sequence: 0,
        })
        .await
        .expect("fresh checkpoint");
    assert_eq!(
        late.await.expect("late fresh subscriber").checkpoint.rows(),
        6
    );
    assert_eq!(capture.await.expect("fresh capture").checkpoint.rows(), 6);
    assert!(original.control.try_recv().is_err());
    terminal.disconnect();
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

#[tokio::test]
async fn a_lost_connection_keeps_the_view_and_a_later_close_keeps_its_output_position() {
    let (terminal, mut view, _requests, updates, mut changes) = start().await;
    updates
        .send(RemoteUpdate::Raw {
            sequence: 0,
            bytes: Bytes::from_static(b"before"),
        })
        .await
        .expect("output");
    updates
        .send(RemoteUpdate::Closed {
            reason: Text::plain("link lost"),
        })
        .await
        .expect("close");
    interrupted(&mut changes, &terminal).await;
    assert!(view.control.try_recv().is_err());
    let typed = tokio::spawn(
        terminal.write_input(view.connection_id, Bytes::from_static(b"typed in the gap")),
    );
    terminal.disconnect();
    assert!(matches!(
        view.control.recv().await,
        Some(ControlFrame::Closed {
            final_sequence: 1,
            ..
        })
    ));
    assert!(typed.await.expect("task").is_err());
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

#[tokio::test]
async fn work_during_a_short_drop_goes_out_once_the_link_is_back() {
    let (terminal, view, _requests, updates, mut changes) = start().await;
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    let typed = tokio::spawn(
        terminal.write_input(view.connection_id, Bytes::from_static(b"typed in the gap")),
    );
    let asked =
        tokio::spawn(terminal.canvas(crate::canvas::CanvasRequest::Remove { keys: vec![] }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!typed.is_finished() && !asked.is_finished());
    let (mut requests, _updates) = reconnect(&terminal).await;
    let (mut input, mut canvas) = (false, false);
    while !(input && canvas) {
        match next_request(&mut requests).await {
            TestRemoteRequest::Control { control, reply } => {
                match control {
                    TerminalControl::Input { bytes } => {
                        assert_eq!(bytes, b"typed in the gap");
                        input = true;
                    }
                    TerminalControl::Canvas { .. } => canvas = true,
                    _ => {}
                }
                reply.send(Ok(Value::Null)).expect("answer");
            }
            TestRemoteRequest::Checkpoint => {}
            _ => panic!("unexpected request"),
        }
    }
    assert!(typed.await.expect("task").is_ok());
    assert!(asked.await.expect("task").is_ok());
    terminal.disconnect();
}

#[tokio::test]
async fn input_behind_a_lost_control_goes_out_once_on_the_next_link() {
    let (terminal, view, mut requests, updates, mut changes) = start().await;
    let first =
        tokio::spawn(terminal.write_input(view.connection_id, Bytes::from_static(b"first")));
    let TestRemoteRequest::Control {
        reply: unanswered, ..
    } = next_request(&mut requests).await
    else {
        panic!("first input expected");
    };
    let second =
        tokio::spawn(terminal.write_input(view.connection_id, Bytes::from_static(b"second")));
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    assert!(first.await.expect("task").is_err());
    drop(unanswered);
    let (mut requests, _updates) = reconnect(&terminal).await;
    loop {
        match next_request(&mut requests).await {
            TestRemoteRequest::Control {
                control: TerminalControl::Input { bytes },
                reply,
            } => {
                assert_eq!(bytes, b"second");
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
    assert!(second.await.expect("task").is_ok());
    terminal.disconnect();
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
async fn a_control_before_the_first_snapshot_waits_for_it() {
    let (connection, mut requests, updates) = test_remote_connection(session());
    let (changes, _receiver) = mpsc::channel(16);
    let terminal = RemoteTerminal::spawn(connection, changes);
    let view = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    let close = tokio::spawn(terminal.control(None, TerminalControl::Close));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(requests.try_recv().is_err());
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"current"),
            next_sequence: 0,
        })
        .await
        .expect("first cut");
    match next_request(&mut requests).await {
        TestRemoteRequest::Control {
            control: TerminalControl::Close,
            reply,
        } => reply.send(Ok(Value::Null)).expect("close result"),
        _ => panic!("close expected"),
    }
    close.await.expect("close task").expect("close confirmed");
    view.await.expect("view");
    terminal.disconnect();
}

#[tokio::test]
async fn command_input_goes_out_without_a_view_but_waits_while_a_person_types() {
    let (terminal, view, mut requests, _updates, _changes) = start().await;
    let sent = terminal.send_input(Bytes::from_static(b"ls\r"));
    match next_request(&mut requests).await {
        TestRemoteRequest::Control {
            control: TerminalControl::Input { bytes },
            reply,
        } => {
            assert_eq!(bytes, b"ls\r");
            reply.send(Ok(Value::Null)).expect("input result");
        }
        _ => panic!("command input expected"),
    }
    match next_request(&mut requests).await {
        TestRemoteRequest::Delivered { reply } => reply.send(()).expect("delivered"),
        _ => panic!("a question whether the terminal has the input expected"),
    }
    sent.await.expect("command input");
    terminal
        .input(view.connection_id, Bytes::from_static(b"x"))
        .expect("a person types");
    match next_request(&mut requests).await {
        TestRemoteRequest::Control { reply, .. } => {
            reply.send(Ok(Value::Null)).expect("input result");
        }
        _ => panic!("view input expected"),
    }
    let refused = terminal.send_input(Bytes::from_static(b"y")).await;
    assert_eq!(
        refused.expect_err("typing").to_string(),
        crate::terminal::someone_typing().to_string()
    );
    terminal.disconnect();
}

#[tokio::test]
async fn command_input_is_answered_only_once_the_terminal_has_it() {
    let (terminal, _view, mut requests, _updates, _changes) = start().await;
    let sent = terminal.send_input(Bytes::from_static(b"ls\r"));
    tokio::pin!(sent);
    match next_request(&mut requests).await {
        TestRemoteRequest::Control {
            control: TerminalControl::Input { .. },
            reply,
        } => reply.send(Ok(Value::Null)).expect("input admitted"),
        _ => panic!("command input expected"),
    }
    let TestRemoteRequest::Delivered { reply } = next_request(&mut requests).await else {
        panic!("a question whether the terminal has the input expected");
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut sent)
            .await
            .is_err()
    );
    reply.send(()).expect("delivered");
    sent.await.expect("command input");
    terminal.disconnect();
}

fn resize(rows: u16, cols: u16, claim: bool) -> TerminalControl {
    TerminalControl::Resize {
        rows,
        cols,
        width_pixels: 0,
        height_pixels: 0,
        cell_width_pixels: 0,
        cell_height_pixels: 0,
        claim,
    }
}

async fn confirm(requests: &mut mpsc::Receiver<TestRemoteRequest>) -> TerminalControl {
    match next_request(requests).await {
        TestRemoteRequest::Control { control, reply } => {
            reply.send(Ok(Value::Null)).expect("control result");
            control
        }
        _ => panic!("control expected"),
    }
}

async fn another_view(
    terminal: &RemoteTerminal,
    requests: &mut mpsc::Receiver<TestRemoteRequest>,
    updates: &mpsc::Sender<RemoteUpdate>,
) -> Subscription {
    let view = terminal.subscribe();
    assert!(matches!(
        next_request(requests).await,
        TestRemoteRequest::Checkpoint
    ));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"initial"),
            next_sequence: 0,
        })
        .await
        .expect("current cut");
    view.await.expect("another view")
}

async fn set_size(
    terminal: &RemoteTerminal,
    view: Uuid,
    control: TerminalControl,
    requests: &mut mpsc::Receiver<TestRemoteRequest>,
    updates: &mpsc::Sender<RemoteUpdate>,
    watcher: &mut Subscription,
) {
    let TerminalControl::Resize { rows, cols, .. } = control else {
        panic!("resize expected");
    };
    let sent = terminal.control(Some(view), control);
    assert!(matches!(
        confirm(requests).await,
        TerminalControl::Resize { claim: true, .. }
    ));
    sent.await.expect("the host takes the size");
    host_size(updates, watcher, rows, cols).await;
}

async fn host_size(
    updates: &mpsc::Sender<RemoteUpdate>,
    watcher: &mut Subscription,
    rows: u16,
    cols: u16,
) {
    updates
        .send(RemoteUpdate::Resize {
            rows,
            cols,
            cell: CELL,
            at_sequence: 0,
        })
        .await
        .expect("host size");
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(2), watcher.control.recv())
            .await
            .expect("new grid")
            .expect("open view");
        if matches!(frame, ControlFrame::Resize { rows: r, cols: c, .. } if (r, c) == (rows, cols))
        {
            break;
        }
    }
}

async fn attach_takes_the_size() -> (
    RemoteTerminal,
    Subscription,
    Subscription,
    mpsc::Receiver<TestRemoteRequest>,
    mpsc::Sender<RemoteUpdate>,
    mpsc::Receiver<SessionChange>,
) {
    let (terminal, mut app, mut requests, updates, changes) = start().await;
    let attach = another_view(&terminal, &mut requests, &updates).await;
    let focused = terminal.control(
        Some(app.connection_id),
        TerminalControl::Focus { focused: true },
    );
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Focus { focused: true }
    ));
    focused.await.expect("focus");
    let app_id = app.connection_id;
    for (view, control) in [
        (app_id, resize(17, 49, false)),
        (attach.connection_id, resize(30, 100, true)),
    ] {
        set_size(&terminal, view, control, &mut requests, &updates, &mut app).await;
    }
    (terminal, app, attach, requests, updates, changes)
}

#[tokio::test]
async fn a_view_that_leaves_after_another_view_took_the_size_gives_no_size() {
    let (terminal, mut app, attach, mut requests, updates, _changes) =
        attach_takes_the_size().await;
    host_size(&updates, &mut app, 50, 150).await;
    drop(attach);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(requests.try_recv().is_err());
    terminal.disconnect();
}

#[tokio::test]
async fn the_focused_view_whose_size_the_host_took_last_sends_it_again() {
    let (terminal, mut first, mut requests, updates, _changes) = start().await;
    let second = another_view(&terminal, &mut requests, &updates).await;
    let blurred = another_view(&terminal, &mut requests, &updates).await;
    let attach = another_view(&terminal, &mut requests, &updates).await;
    let focused = terminal.control(
        Some(first.connection_id),
        TerminalControl::Focus { focused: true },
    );
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Focus { focused: true }
    ));
    focused.await.expect("focus");
    let first_id = first.connection_id;
    set_size(
        &terminal,
        first_id,
        resize(18, 60, false),
        &mut requests,
        &updates,
        &mut first,
    )
    .await;
    for (id, control) in [
        (second.connection_id, resize(24, 80, false)),
        (blurred.connection_id, resize(40, 90, false)),
    ] {
        terminal
            .control(Some(id), TerminalControl::Focus { focused: true })
            .await
            .expect("focus");
        set_size(&terminal, id, control, &mut requests, &updates, &mut first).await;
    }
    terminal
        .control(
            Some(blurred.connection_id),
            TerminalControl::Focus { focused: false },
        )
        .await
        .expect("blur");
    set_size(
        &terminal,
        attach.connection_id,
        resize(30, 100, true),
        &mut requests,
        &updates,
        &mut first,
    )
    .await;
    terminal.unsubscribe(attach.connection_id);
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Resize {
            rows: 24,
            cols: 80,
            ..
        }
    ));
    terminal.disconnect();
}

#[tokio::test]
async fn a_focused_view_claims_the_size_only_when_a_person_acts_there() {
    let (terminal, mut view, mut requests, updates, _changes) = start().await;
    let id = view.connection_id;
    let focused = terminal.control(Some(id), TerminalControl::Focus { focused: true });
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Focus { focused: true }
    ));
    focused.await.expect("focus");
    set_size(
        &terminal,
        id,
        resize(10, 40, false),
        &mut requests,
        &updates,
        &mut view,
    )
    .await;
    let resized = terminal.control(Some(id), resize(12, 50, false));
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Resize {
            rows: 12,
            cols: 50,
            claim: false,
            ..
        }
    ));
    resized.await.expect("the host decides");
    host_size(&updates, &mut view, 30, 100).await;
    for focused in [false, true] {
        let changed = terminal.control(Some(id), TerminalControl::Focus { focused });
        assert!(matches!(
            confirm(&mut requests).await,
            TerminalControl::Focus { focused: was } if was == focused
        ));
        changed.await.expect("focus change");
    }
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Resize {
            rows: 12,
            cols: 50,
            claim: true,
            ..
        }
    ));
    terminal.disconnect();
}

#[tokio::test]
async fn a_focus_that_a_view_gives_back_after_it_attached_again_claims_no_size() {
    let (terminal, mut view, mut requests, updates, _changes) = start().await;
    let id = view.connection_id;
    let focused = terminal.control(Some(id), TerminalControl::Focus { focused: true });
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Focus { focused: true }
    ));
    focused.await.expect("focus");
    set_size(
        &terminal,
        id,
        resize(10, 40, false),
        &mut requests,
        &updates,
        &mut view,
    )
    .await;
    let resized = terminal.control(Some(id), resize(12, 50, false));
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Resize {
            rows: 12,
            cols: 50,
            claim: false,
            ..
        }
    ));
    resized.await.expect("the host decides");
    host_size(&updates, &mut view, 30, 100).await;
    let blurred = terminal.control(Some(id), TerminalControl::Focus { focused: false });
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Focus { focused: false }
    ));
    blurred.await.expect("blur");
    let back = terminal.focus(id, true, true);
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Focus { focused: true }
    ));
    back.await.expect("focus back");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(requests.try_recv().is_err());
    terminal.disconnect();
}

#[tokio::test]
async fn a_focus_that_an_app_gives_back_after_a_reconnect_claims_no_size() {
    let (terminal, mut view, mut requests, updates, mut changes) = start().await;
    let id = view.connection_id;
    let focused = terminal.control(Some(id), TerminalControl::Focus { focused: true });
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Focus { focused: true }
    ));
    focused.await.expect("focus");
    set_size(
        &terminal,
        id,
        resize(10, 40, false),
        &mut requests,
        &updates,
        &mut view,
    )
    .await;
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    let blurred = terminal.control(Some(id), TerminalControl::Focus { focused: false });
    let (mut requests, _updates) = reconnect(&terminal).await;
    for focused in [true, false] {
        assert!(matches!(
            confirm(&mut requests).await,
            TerminalControl::Focus { focused: was } if was == focused
        ));
    }
    blurred.await.expect("blur");
    let back = terminal.control(Some(id), TerminalControl::Focus { focused: true });
    assert!(matches!(
        confirm(&mut requests).await,
        TerminalControl::Focus { focused: true }
    ));
    back.await.expect("focus again");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(requests.try_recv().is_err());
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
async fn output_keeps_flowing_while_the_host_has_not_acknowledged_input() {
    let (terminal, mut subscriber, mut requests, updates, _changes) = start().await;
    let admitted = terminal.write_input(subscriber.connection_id, Bytes::from_static(b"first"));
    tokio::pin!(admitted);
    let first = match next_request(&mut requests).await {
        TestRemoteRequest::Control {
            control: TerminalControl::Input { bytes },
            reply,
        } => {
            assert_eq!(bytes, b"first");
            reply
        }
        _ => panic!("input expected"),
    };
    terminal
        .input(subscriber.connection_id, Bytes::from_static(b"second"))
        .expect("second input");
    for sequence in 0..20 {
        updates
            .send(RemoteUpdate::Raw {
                sequence,
                bytes: Bytes::from_static(b"live"),
            })
            .await
            .expect("raw");
        let frame = tokio::time::timeout(Duration::from_secs(1), subscriber.data.recv())
            .await
            .expect("output not blocked")
            .expect("frame");
        assert_eq!(frame.sequence, sequence);
    }
    assert!(requests.try_recv().is_err());
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut admitted)
            .await
            .is_err()
    );
    first.send(Ok(Value::Null)).expect("first result");
    admitted.await.expect("input admission acknowledged");
    match next_request(&mut requests).await {
        TestRemoteRequest::Control {
            control: TerminalControl::Input { bytes },
            reply,
        } => {
            assert_eq!(bytes, b"second");
            reply.send(Ok(Value::Null)).expect("second result");
        }
        _ => panic!("second input expected"),
    }
    terminal.disconnect();
}

#[tokio::test(start_paused = true)]
async fn a_view_that_fell_behind_gets_a_new_screen_as_soon_as_it_has_read_what_waited() {
    let (terminal, mut view, mut requests, updates, _changes) = start().await;
    tokio::time::sleep(LOOK_AGAIN).await;
    let behind = DATA_CAPACITY as u64 + 1;
    for sequence in 0..behind {
        updates
            .send(RemoteUpdate::Raw {
                sequence,
                bytes: Bytes::from_static(b"x"),
            })
            .await
            .expect("output");
    }
    while updates.capacity() < updates.max_capacity() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    while view.data.try_recv().is_ok() {}
    let read = tokio::time::Instant::now();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    assert_eq!(read.elapsed(), Duration::ZERO);
    let unanswered = tokio::time::timeout(BOOTSTRAP_TIMEOUT * 2, requests.recv()).await;
    assert!(matches!(
        unanswered,
        Ok(Some(TestRemoteRequest::Checkpoint))
    ));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"caught up"),
            next_sequence: behind,
        })
        .await
        .expect("current cut");
    assert!(matches!(
        view.control.recv().await,
        Some(ControlFrame::Snapshot { next_sequence, .. }) if next_sequence == behind
    ));
    terminal.disconnect();
}

#[tokio::test(start_paused = true)]
async fn a_late_view_that_is_offered_an_older_screen_than_it_needs_gets_a_newer_one() {
    let (terminal, mut view, mut requests, updates, _changes) = start().await;
    for sequence in 0..5 {
        updates
            .send(RemoteUpdate::Raw {
                sequence,
                bytes: Bytes::from_static(b"x"),
            })
            .await
            .expect("output");
        view.data.recv().await.expect("output");
    }
    let late = terminal.subscribe();
    for (cut, screen) in [(3, b"older"), (5, b"newer")] {
        assert!(matches!(
            next_request(&mut requests).await,
            TestRemoteRequest::Checkpoint
        ));
        updates
            .send(RemoteUpdate::Checkpoint {
                checkpoint: checkpoint(4, 20, screen),
                next_sequence: cut,
            })
            .await
            .expect("cut");
    }
    assert_eq!(late.await.expect("late view").next_sequence, 5);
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
fn the_output_kept_for_late_views_is_no_more_than_a_view_can_have_waiting() {
    let mut recent = Recent::default();
    let whole_write = Bytes::from(vec![b'x'; MAX_RAW_BYTES]);
    for sequence in 0..DATA_CAPACITY as u64 {
        recent.push(DataFrame {
            sequence,
            bytes: whole_write.clone(),
        });
    }
    let kept = recent.since(0);
    assert!(kept.iter().map(|frame| frame.bytes.len()).sum::<usize>() <= DATA_BYTES);
    assert_eq!(
        kept.last().map(|frame| frame.sequence),
        Some(DATA_CAPACITY as u64 - 1)
    );
}

#[tokio::test]
async fn a_future_capture_waits_for_the_original_stream_instead_of_skipping_output() {
    let (terminal, mut original, mut requests, updates, _changes) = start().await;
    let late = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"xx"),
            next_sequence: 2,
        })
        .await
        .expect("ahead capture");
    tokio::pin!(late);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut late)
            .await
            .is_err()
    );
    for sequence in 0..2 {
        updates
            .send(RemoteUpdate::Raw {
                sequence,
                bytes: Bytes::from_static(b"x"),
            })
            .await
            .expect("intermediate output");
        assert_eq!(
            original
                .data
                .recv()
                .await
                .expect("original receives every byte")
                .sequence,
            sequence
        );
    }
    let late = late.await.expect("late subscriber");
    assert_eq!(late.next_sequence, 2);
    assert!(original.control.try_recv().is_err());
    terminal.disconnect();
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

#[tokio::test]
async fn work_for_a_paused_terminal_wakes_it_and_goes_out_on_the_next_connection() {
    let (terminal, _view, _requests, _updates, mut changes) = start().await;
    terminal.show(false);
    let next = |changes: &mut mpsc::Receiver<SessionChange>| {
        let change = changes.try_recv();
        change.ok()
    };
    for _ in 0..200 {
        if terminal.is_paused() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(matches!(
        next(&mut changes),
        Some(SessionChange::RemotePaused { .. })
    ));
    let interrupt = tokio::spawn(terminal.control(None, TerminalControl::Interrupt));
    let change = tokio::time::timeout(Duration::from_secs(1), changes.recv())
        .await
        .expect("wake timeout")
        .expect("wake");
    assert!(
        matches!(change, SessionChange::RemoteWanted { instance_id, .. } if instance_id == terminal.instance_id)
    );
    let (connection, mut requests, updates) = test_remote_connection(RemoteSession {
        incarnation_id: terminal.incarnation_id,
        ..session()
    });
    assert!(terminal.resume(connection));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"awake"),
            next_sequence: 3,
        })
        .await
        .expect("new cut");
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Control { .. }
    ));
    interrupt.abort();
    terminal.disconnect();
}

#[tokio::test]
async fn a_hidden_terminal_with_an_open_document_stays_connected_until_the_document_closes() {
    let (terminal, _view, mut requests, _updates, mut changes) = start().await;
    let ends = terminal
        .document(Uuid::now_v7(), "notes.md".to_owned(), "Ana".to_owned())
        .await
        .expect("document");
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::PipeOpen { .. }
    ));
    terminal.show(false);
    assert!(
        tokio::time::timeout(Duration::from_millis(400), changes.recv())
            .await
            .is_err()
    );
    assert!(!terminal.is_interrupted());
    drop(ends);
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(1), changes.recv())
            .await
            .expect("pause timeout"),
        Some(SessionChange::RemotePaused { .. })
    ));
    terminal.disconnect();
}

#[tokio::test(start_paused = true)]
async fn a_hidden_terminal_pauses_as_soon_as_nobody_waits_for_its_screen() {
    let (terminal, _view, mut requests, _updates, mut changes) = start().await;
    let late = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    terminal.show(false);
    assert!(
        tokio::time::timeout(Duration::from_millis(300), changes.recv())
            .await
            .is_err()
    );
    drop(late);
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(1), changes.recv())
            .await
            .expect("pause timeout"),
        Some(SessionChange::RemotePaused { .. })
    ));
    terminal.disconnect();
}
