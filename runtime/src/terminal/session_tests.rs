use super::super::{
    BlockedKind, ContextPlace, Picture, PlaceKind, ProgramState, ProgramStatus,
    TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES, TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
};
use super::*;

async fn shell(
    script: &str,
) -> (
    TerminalSession,
    mpsc::Receiver<SessionChange>,
    tempfile::TempDir,
) {
    let services =
        crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1);
    shell_with(script, services).await
}

async fn shell_with(
    script: &str,
    services: crate::canvas::CanvasServices,
) -> (
    TerminalSession,
    mpsc::Receiver<SessionChange>,
    tempfile::TempDir,
) {
    let root = tempfile::tempdir().expect("temporary cwd");
    let directory = kodosi_os::fs::canonicalize(root.path()).expect("canonical cwd");
    let (changes, receiver) = mpsc::channel(128);
    let session = TerminalSession::spawn(
        Uuid::now_v7(),
        Uuid::now_v7(),
        PathBuf::from("/bin/sh"),
        vec!["-c".to_owned(), script.to_owned()],
        directory.clone(),
        None,
        None,
        Vec::new(),
        Default::default(),
        CanvasHandle::spawn(Uuid::now_v7(), &std::env::temp_dir(), services),
        SessionChat::alone(),
        watch::channel(TerminalLook::Dark).1,
        directory.join("files"),
        changes,
    )
    .await
    .expect("real shell");
    (session, receiver, root)
}

async fn wait_text(subscription: &mut Subscription, text: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let outcome = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let frame = subscription
                .data
                .recv()
                .await
                .expect("terminal data before marker");
            bytes.extend_from_slice(&frame.bytes);
            if bytes.windows(text.len()).any(|window| window == text) {
                break;
            }
        }
    })
    .await;
    assert!(outcome.is_ok(), "missing {text:?}; received {bytes:?}");
    bytes
}

#[tokio::test]
async fn launch_exposes_its_terminal_context_and_preserves_terminal_setup() {
    let (session, mut changes, root) = shell(
        r#"while [ ! -f ready ]; do sleep 0.01; done
printf '%s' "${KODOSI_SESSION_ID-}" > session-id
printf '%s %s %s %s' "$TERM" "${TERM_PROGRAM-}" "${TERM_PROGRAM_VERSION-}" "${KODOSI_VERSION-}" > term
pwd -P > cwd
stty size > size
stty -echo
printf LAUNCH-READY
exec /bin/cat"#,
    )
    .await;
    let mut subscription = session.subscribe().await.expect("subscribe");
    std::fs::write(root.path().join("ready"), b"").expect("release shell");
    wait_text(&mut subscription, b"LAUNCH-READY").await;
    session
        .input(
            subscription.connection_id,
            Bytes::from_static(b"launch-input\n"),
        )
        .expect("input");
    wait_text(&mut subscription, b"launch-input").await;
    session.close().await.expect("close");

    let marker = std::fs::read_to_string(root.path().join("session-id")).expect("terminal context");
    let actual = Uuid::parse_str(&marker).expect("a terminal identifier");
    let ended = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(change) = changes.recv().await {
            if let SessionChange::Ended { id, .. } = change {
                return id;
            }
        }
        panic!("terminal ended without its identity");
    })
    .await
    .expect("terminal completion");
    assert_eq!(actual, ended);
    assert_eq!(
        std::fs::read_to_string(root.path().join("term")).expect("terminal type"),
        format!(
            "xterm-256color ghostty 1.4.1-dev {}",
            crate::PRODUCT_VERSION
        )
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("cwd")).expect("working directory"),
        format!(
            "{}\n",
            kodosi_os::fs::canonicalize(root.path())
                .expect("canonical cwd")
                .display()
        )
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("size")).expect("terminal size"),
        "32 120\n"
    );
}

#[tokio::test]
async fn invalid_geometry_is_rejected_without_stopping_the_process() {
    let (session, _changes, _root) = shell("stty -echo; exec /bin/cat").await;
    let mut subscription = session.subscribe().await.expect("subscribe");
    let size = TerminalSize::new(20, 80).expect("size");
    let invalid = TerminalPixelGeometry::new(800, 400, 11, 20).expect("nonzero geometry");
    assert!(matches!(
        session
            .resize(subscription.connection_id, size, Some(invalid), true)
            .await,
        Err(Error::Invalid(_))
    ));
    assert!(!session.is_closed());
    session
        .input(
            subscription.connection_id,
            Bytes::from_static(b"after-rejected-resize\n"),
        )
        .expect("input");
    wait_text(&mut subscription, b"after-rejected-resize").await;
    let cut = session
        .checkpoint(subscription.connection_id)
        .await
        .expect("checkpoint");
    assert_eq!(cut.checkpoint.size(), TerminalSize::default());
    session.close().await.expect("close");
}

async fn remote_control(
    session: &TerminalSession,
    connection_id: Uuid,
    authorization: &CancellationToken,
    control: TerminalControl,
) {
    let (reply, result) = oneshot::channel();
    session
        .host_requests
        .send(HostRequest::Control {
            connection_id,
            control,
            authorization: authorization.clone(),
            reply,
        })
        .await
        .expect("host request");
    result
        .await
        .expect("control reply")
        .expect("accepted control");
}

#[tokio::test]
async fn a_focus_that_comes_back_with_its_connection_or_from_another_device_takes_no_size() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let used = session.subscribe().await.expect("used");
    let back = session.subscribe().await.expect("back");
    let size = |rows, cols| TerminalSize::new(rows, cols).expect("size");
    session
        .focus(used.connection_id, true, false)
        .await
        .expect("focus");
    session
        .resize(used.connection_id, size(18, 60), None, false)
        .await
        .expect("the view in use sets the size");
    assert!(
        session
            .resize(back.connection_id, size(30, 100), None, false)
            .await
            .is_err()
    );
    session
        .focus(back.connection_id, true, true)
        .await
        .expect("focus back");

    let phone = Uuid::now_v7();
    let authorization = CancellationToken::new();
    let (reply, refused) = oneshot::channel();
    session
        .host_requests
        .send(HostRequest::Control {
            connection_id: phone,
            control: TerminalControl::Resize {
                rows: 40,
                cols: 120,
                width_pixels: 0,
                height_pixels: 0,
                cell_width_pixels: 0,
                cell_height_pixels: 0,
                claim: false,
            },
            authorization: authorization.clone(),
            reply,
        })
        .await
        .expect("host request");
    assert!(refused.await.expect("control reply").is_err());
    remote_control(
        &session,
        phone,
        &authorization,
        TerminalControl::Focus { focused: true },
    )
    .await;

    let cut = session
        .checkpoint(used.connection_id)
        .await
        .expect("checkpoint");
    assert_eq!(cut.checkpoint.size(), size(18, 60));
    session.close().await.expect("close");
}

#[tokio::test]
async fn the_focused_view_that_took_the_size_last_takes_it_back() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let first = session.subscribe().await.expect("first");
    let second = session.subscribe().await.expect("second");
    let blurred = session.subscribe().await.expect("blurred");
    let attach = session.subscribe().await.expect("attach");
    let size = |rows, cols| TerminalSize::new(rows, cols).expect("size");
    for (view, rows, cols) in [
        (&first, 18, 60),
        (&second, 24, 80),
        (&first, 20, 70),
        (&blurred, 40, 90),
    ] {
        session
            .focus(view.connection_id, true, false)
            .await
            .expect("focus");
        session
            .resize(view.connection_id, size(rows, cols), None, false)
            .await
            .expect("the focused view sets the size");
    }
    session
        .focus(blurred.connection_id, false, false)
        .await
        .expect("blur");
    session
        .resize(attach.connection_id, size(30, 100), None, true)
        .await
        .expect("an attach claims the size");
    session.unsubscribe(attach.connection_id);
    let cut = session
        .checkpoint(first.connection_id)
        .await
        .expect("checkpoint");
    assert_eq!(cut.checkpoint.size(), size(20, 70));
    session.close().await.expect("close");
}

#[tokio::test]
async fn a_focused_view_that_only_changes_its_size_leaves_the_size_with_the_view_in_use() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let away = session.subscribe().await.expect("view nobody uses");
    let used = session.subscribe().await.expect("view in use");
    let size = |rows, cols| TerminalSize::new(rows, cols).expect("size");
    session
        .focus(away.connection_id, true, false)
        .await
        .expect("focus");
    session
        .resize(away.connection_id, size(18, 60), None, false)
        .await
        .expect("size of the focused view");
    session
        .focus(used.connection_id, true, false)
        .await
        .expect("a person focuses the other view");
    session
        .resize(used.connection_id, size(30, 100), None, false)
        .await
        .expect("the first size of the view in use");
    assert!(
        session
            .resize(away.connection_id, size(24, 80), None, false)
            .await
            .is_err()
    );
    let cut = session
        .checkpoint(used.connection_id)
        .await
        .expect("checkpoint");
    assert_eq!(cut.checkpoint.size(), size(30, 100));
    session.close().await.expect("close");
}

#[tokio::test]
async fn command_input_waits_while_a_person_types() {
    let (session, _changes, _root) = shell("stty raw -echo; exec /bin/cat").await;
    let view = session.subscribe().await.expect("view");
    session
        .send_input(Bytes::from_static(b"agent"))
        .await
        .expect("no one types yet");
    session
        .write_input(view.connection_id, Bytes::from_static(b"person"))
        .await
        .expect("a person types");
    let refused = session.send_input(Bytes::from_static(b"agent")).await;
    assert_eq!(
        refused.expect_err("typing").to_string(),
        someone_typing().to_string()
    );
    session.close().await.expect("close");
}

#[tokio::test]
async fn dropping_a_view_releases_aggregated_focus_without_explicit_unsubscribe() {
    let (session, _changes, root) = shell(
        r"stty raw -echo; while [ ! -f ready ]; do sleep 0.01; done; printf '\033[?1004hREADY'; exec /bin/cat",
    )
    .await;
    let mut observer = session.subscribe().await.expect("observer");
    let first = session.subscribe().await.expect("first");
    let second = session.subscribe().await.expect("second");
    std::fs::write(root.path().join("ready"), b"").expect("release fixture output");
    wait_text(&mut observer, b"READY").await;
    session
        .focus(first.connection_id, true, false)
        .await
        .expect("focus first");
    wait_text(&mut observer, b"\x1b[I").await;
    session
        .focus(second.connection_id, true, false)
        .await
        .expect("focus second");
    drop(first);
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(observer.data.try_recv().is_err());
    drop(second);
    wait_text(&mut observer, b"\x1b[O").await;
    session.close().await.expect("close");
}

#[tokio::test]
async fn canceled_host_authorization_cannot_resize_focus_or_close() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let subscription = session.subscribe().await.expect("subscribe");
    let authorization = CancellationToken::new();
    authorization.cancel();
    let connection_id = Uuid::now_v7();
    for control in [
        TerminalControl::Close,
        TerminalControl::Focus { focused: true },
        TerminalControl::Resize {
            rows: 10,
            cols: 10,
            width_pixels: 0,
            height_pixels: 0,
            cell_width_pixels: 0,
            cell_height_pixels: 0,
            claim: true,
        },
    ] {
        let (reply, result) = oneshot::channel();
        session
            .host_requests
            .send(HostRequest::Control {
                connection_id,
                control,
                authorization: authorization.clone(),
                reply,
            })
            .await
            .expect("host request");
        assert!(result.await.expect("rejection").is_err());
    }
    assert_eq!(
        session
            .checkpoint(subscription.connection_id)
            .await
            .expect("checkpoint")
            .checkpoint
            .size(),
        TerminalSize::default()
    );
    session.close().await.expect("close");
}

#[tokio::test]
async fn resize_checkpoint_precedes_bootstrap_barrier_at_the_same_output_cut() {
    let (session, _changes, _root) = shell("sleep 30").await;
    let subscription = session.subscribe().await.expect("subscribe");
    let mut output = session.output();
    let size = TerminalSize::new(16, 48).expect("size");
    session
        .resize(subscription.connection_id, size, None, true)
        .await
        .expect("resize");
    let request_id = Uuid::now_v7();
    let (reply, result) = oneshot::channel();
    session
        .host_requests
        .send(HostRequest::Bootstrap {
            request_id,
            history: true,
            image_data_bytes: TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
            reply,
        })
        .await
        .expect("bootstrap");
    let cut = result.await.expect("bootstrap reply").expect("cut");
    let mut resized = false;
    loop {
        match output.recv().await.expect("ordered frame") {
            PublishedFrame::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            } => {
                assert_eq!((rows, cols), (size.rows(), size.cols()));
                assert_eq!(cell, CellPixels::default());
                assert_eq!(at_sequence, cut.next_sequence);
                resized = true;
            }
            PublishedFrame::BootstrapBarrier {
                request_id: received,
            } if received == request_id => {
                assert!(resized);
                break;
            }
            PublishedFrame::Raw { .. } | PublishedFrame::Metadata(_) => {}
            _ => panic!("unexpected publication frame"),
        }
    }
    session.close().await.expect("close");
}

#[tokio::test]
async fn a_remote_bootstrap_holds_image_pixels_up_to_its_budget() {
    let (width, height) = (1100, 1000);
    let mut compressed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut compressed, &vec![0x7f; width * height * 4]).expect("compress");
    let payload = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        compressed.finish().expect("compressed image"),
    );
    let (session, _changes, root) =
        shell("while [ ! -f image ]; do sleep 0.01; done; cat image; printf IMAGE-SHOWN; sleep 30")
            .await;
    let mut subscription = session.subscribe().await.expect("subscribe");
    let geometry = TerminalPixelGeometry::new(640, 320, 8, 16).expect("geometry");
    session
        .resize(
            subscription.connection_id,
            TerminalSize::new(20, 80).expect("size"),
            Some(geometry),
            true,
        )
        .await
        .expect("resize");
    let staged = root.path().join("image.new");
    std::fs::write(
        &staged,
        format!("\x1b_Ga=T,f=32,o=z,s={width},v={height},i=1,q=2;{payload}\x1b\\"),
    )
    .expect("image");
    std::fs::rename(&staged, root.path().join("image")).expect("show image");
    wait_text(&mut subscription, b"IMAGE-SHOWN").await;

    let local = session
        .checkpoint(subscription.connection_id)
        .await
        .expect("local checkpoint");
    let _publication = session.output();
    let mut remote = Vec::new();
    for image_data_bytes in [
        TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
        TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES,
    ] {
        let (reply, result) = oneshot::channel();
        session
            .host_requests
            .send(HostRequest::Bootstrap {
                request_id: Uuid::now_v7(),
                history: true,
                image_data_bytes,
                reply,
            })
            .await
            .expect("bootstrap");
        let cut = result
            .await
            .expect("bootstrap reply")
            .expect("remote checkpoint");
        remote.push(cut.checkpoint.snapshot().len());
    }

    assert!(local.checkpoint.snapshot().len() > width * height * 4);
    assert!(remote[0] < 64 * 1024);
    assert!(remote[1] > width * height * 4);
    session.close().await.expect("close");
}

#[tokio::test]
async fn simultaneous_close_waiters_confirm_reaping_even_with_full_admission_queue() {
    let (session, mut changes, root) = shell(
        "trap '' HUP TERM; while [ ! -f ready ]; do sleep 0.01; done; printf READY; sleep 30",
    )
    .await;
    let mut subscription = session.subscribe().await.expect("subscribe");
    std::fs::write(root.path().join("ready"), b"").expect("release resistant shell");
    wait_text(&mut subscription, b"READY").await;
    for _ in 0..COMMAND_CAPACITY * 2 {
        drop(session.input(subscription.connection_id, Bytes::from_static(b"x")));
    }
    let close_one = session.close();
    let close_two = session.close();
    assert!(session.is_closed());
    assert!(
        session
            .input(subscription.connection_id, Bytes::from_static(b"late"))
            .is_err()
    );
    let (first, second) = tokio::join!(close_one, close_two);
    first.expect("first waiter");
    second.expect("second waiter");
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            if matches!(changes.recv().await, Some(SessionChange::Ended { .. })) {
                break;
            }
        }
    })
    .await
    .expect("ended notification");
}

#[tokio::test]
#[expect(
    clippy::significant_drop_tightening,
    reason = "actor.run consumes the actor and reaps the real PTY; there is no value left to drop"
)]
async fn revoked_pending_input_is_discarded_before_a_real_pty_write() {
    let root = tempfile::tempdir().expect("cwd");
    let directory = kodosi_os::fs::canonicalize(root.path()).expect("canonical");
    let emulator =
        SessionTerminalHandle::spawn(TerminalSize::default(), Vec::new(), TerminalLook::Dark)
            .expect("emulator");
    let (pty, reader) = KodosiPty::spawn_program(
        Path::new("/bin/sh"),
        &["-c".to_owned(), "stty raw -echo; exec /bin/cat".to_owned()],
        directory.to_str(),
        32,
        120,
        &[],
        None,
    )
    .expect("pty");
    let (_commands, command_rx) = mpsc::channel(1);
    let (_host, host_rx) = mpsc::channel(1);
    let (output, _) = broadcast::channel(16);
    let (changes, _) = mpsc::channel(16);
    let (completed, _) = watch::channel(None);
    let authorization = CancellationToken::new();
    let canvas = CanvasHandle::spawn(
        Uuid::now_v7(),
        &std::env::temp_dir(),
        crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1),
    );
    let chat = SessionChat::alone().handle;
    let mut actor = LocalActor {
        id: Uuid::now_v7(),
        incarnation: Uuid::now_v7(),
        pty,
        reader,
        emulator,
        commands: command_rx,
        host: host_rx,
        output,
        changes,
        cancellation: CancellationToken::new(),
        completed,
        input_budget: Arc::new(Semaphore::new(MAX_PENDING_BYTES)),
        subscribers: Subscribers::default(),
        queue: VecDeque::new(),
        focused: HashMap::new(),
        resize_owner: None,
        requested: HashMap::new(),
        typed_at: None,
        size: TerminalSize::default(),
        cell: CellPixels::default(),
        sequence: 0,
        host_stop_reply: None,
        program: None,
        account: None,
        agent: RunningAgent::default(),
        clear_line: "\x05\x15",
        shell: "zsh".to_owned(),
        start: None,
        typed_line: None,
        output_at: None,
        prompt: false,
        viewers: HashMap::new(),
        owner: None,
        local_view: false,
        working_directory: directory.clone(),
        observed_directory: None,
        title: None,
        published_title: None,
        status: ProgramStatusRecords::default(),
        status_program: None,
        published_status: None,
        contexts: Contexts::default(),
        published_context: None,
        canvas: canvas.clone(),
        canvas_state: canvas.state(),
        canvas_due: false,
        screen_available: watch::channel(false).1,
        chat_linked: chat.linked(),
        published_chat: (None, 0, None),
        chat,
        host_look: watch::channel(TerminalLook::Dark).1,
        look: TerminalLook::Dark,
        files: std::env::temp_dir().join(Uuid::now_v7().to_string()),
        saving: JoinSet::new(),
        stopped: false,
        rested: false,
        branch_changes: None,
        metadata_dirty: false,
        next_program_check: tokio::time::Instant::now(),
        next_refresh: tokio::time::Instant::now(),
    };
    actor
        .enqueue(
            Bytes::from_static(b"REVOKED\n"),
            Some(authorization.clone()),
        )
        .expect("queued input");
    authorization.cancel();
    assert!(actor.pending_input().is_none());
    assert!(actor.queue.is_empty());
    assert_eq!(actor.input_budget.available_permits(), MAX_PENDING_BYTES);
    actor
        .enqueue(Bytes::from_static(b"ALLOWED\n"), None)
        .expect("allowed input");
    let mut captured = Vec::new();
    let mut buffer = [0_u8; 4096];
    tokio::time::timeout(Duration::from_secs(2), async {
        while !captured.windows(7).any(|slice| slice == b"ALLOWED") {
            let input = actor.pending_input();
            match actor
                .reader
                .transfer(&mut buffer, input.as_deref())
                .await
                .expect("pty transfer")
            {
                Transfer::Wrote(count) => actor.wrote(count),
                Transfer::Read(count) => {
                    assert!(count > 0);
                    captured.extend_from_slice(&buffer[..count]);
                }
            }
        }
    })
    .await
    .expect("allowed output");
    assert!(!captured.windows(7).any(|slice| slice == b"REVOKED"));
    actor.cancellation.cancel();
    actor.run().await;
}

#[tokio::test]
async fn the_people_of_a_terminal_with_every_viewer_fit_its_metadata() {
    use super::super::TerminalMetadata;
    use crate::protocol::TERMINAL_VIEWERS_MOST;
    let (session, mut changes, _root) = shell("exec /bin/cat").await;
    let owner = Some(Uuid::now_v7().to_string());
    session
        .host_requests
        .send(HostRequest::ResetPresence { owner })
        .await
        .expect("owner");
    for _ in 0..TERMINAL_VIEWERS_MOST {
        let (connection_id, user_id) = (Uuid::now_v7(), Uuid::now_v7().to_string());
        session
            .host_requests
            .send(HostRequest::Connected {
                connection_id,
                user_id,
            })
            .await
            .expect("viewer");
    }
    let _view = session.subscribe().await.expect("the owner views it here");
    let mut people = 0;
    while let Ok(Some(change)) =
        tokio::time::timeout(Duration::from_millis(500), changes.recv()).await
    {
        if let SessionChange::Presence { users, .. } = change {
            people = users.len();
            let metadata = TerminalMetadata {
                connected_users: users,
                ..TerminalMetadata::default()
            };
            assert!(metadata.is_valid(), "{people} people");
        }
    }
    assert_eq!(people, TERMINAL_VIEWERS_MOST);
    session.close().await.expect("close");
}

#[tokio::test]
async fn only_a_device_of_the_owner_tells_the_host_that_the_terminal_was_seen() {
    let (session, mut changes, _root) = shell("exec /bin/cat").await;
    let owner = Uuid::now_v7().to_string();
    session
        .host_requests
        .send(HostRequest::ResetPresence {
            owner: Some(owner.clone()),
        })
        .await
        .expect("owner");
    let (friend_view, owner_view) = (Uuid::now_v7(), Uuid::now_v7());
    for (connection_id, user_id) in [
        (friend_view, Uuid::now_v7().to_string()),
        (owner_view, owner),
    ] {
        session
            .host_requests
            .send(HostRequest::Connected {
                connection_id,
                user_id,
            })
            .await
            .expect("viewer");
    }
    let seen = |changes: &mut mpsc::Receiver<SessionChange>| {
        std::iter::from_fn(|| changes.try_recv().ok())
            .filter(|change| matches!(change, SessionChange::Seen { .. }))
            .count()
    };
    let authorization = CancellationToken::new();
    remote_control(&session, friend_view, &authorization, TerminalControl::Seen).await;
    assert_eq!(seen(&mut changes), 0);
    remote_control(&session, owner_view, &authorization, TerminalControl::Seen).await;
    assert_eq!(seen(&mut changes), 1);
    session.close().await.expect("close");
}

#[tokio::test]
async fn only_a_device_of_the_owner_puts_this_computers_screen_on_the_canvas_or_watches_it() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let owner = Uuid::now_v7().to_string();
    session
        .host_requests
        .send(HostRequest::ResetPresence {
            owner: Some(owner.clone()),
        })
        .await
        .expect("owner");
    let (friend_view, owner_view) = (Uuid::now_v7(), Uuid::now_v7());
    for (connection_id, user_id) in [
        (friend_view, Uuid::now_v7().to_string()),
        (owner_view, owner),
    ] {
        session
            .host_requests
            .send(HostRequest::Connected {
                connection_id,
                user_id,
            })
            .await
            .expect("viewer");
    }
    let not_the_owner = text!("Only the devices of this computer's owner watch its screen.");
    let unavailable = text!("This computer cannot share its screen.");
    for (connection_id, refusal) in [(friend_view, &not_the_owner), (owner_view, &unavailable)] {
        let (reply, shown) = oneshot::channel();
        session
            .host_requests
            .send(HostRequest::Control {
                connection_id,
                control: TerminalControl::Canvas {
                    request: crate::canvas::CanvasRequest::ShowScreen,
                },
                authorization: CancellationToken::new(),
                reply,
            })
            .await
            .expect("request");
        assert_eq!(shown.await.expect("reply").err().as_ref(), Some(refusal));
    }
    let (reply, opened) = oneshot::channel();
    session
        .host_requests
        .send(HostRequest::Document {
            connection_id: friend_view,
            key: crate::canvas::SCREEN_PIPE.to_owned(),
            name: "Friend".to_owned(),
            reply,
        })
        .await
        .expect("pipe");
    assert_eq!(opened.await.expect("reply").err(), Some(not_the_owner));
    session.close().await.expect("close");
}

#[tokio::test]
async fn a_program_on_this_computer_never_watches_its_screen() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let opened = pipe(
        &session.canvas,
        &session.chat,
        crate::canvas::SCREEN_PIPE,
        Uuid::now_v7().to_string(),
        Uuid::now_v7().to_string(),
        "Ana".to_owned(),
        true,
    )
    .await;
    assert_eq!(
        opened.err(),
        Some(text!(
            "Only the other devices of this computer's owner watch its screen."
        ))
    );
    session.close().await.expect("close");
}

async fn next_status(changes: &mut mpsc::Receiver<SessionChange>) -> Option<ProgramStatus> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(SessionChange::Status { status, .. }) = changes.recv().await {
                break status;
            }
        }
    })
    .await
    .expect("program status change")
}

#[tokio::test]
async fn a_program_status_report_reaches_the_host_and_the_people_who_view_the_terminal() {
    let (session, mut changes, _root) = shell(
        "printf '\\033]7501;state=blocked:kind=permission:app=claude-code:msg=QWxsb3c/\\007'; exec /bin/cat",
    )
    .await;
    let mut output = session.output();
    let expected = ProgramStatus {
        state: ProgramState::Blocked,
        kind: Some(BlockedKind::Permission),
        progress: None,
        title: None,
        message: Some("Allow?".to_owned()),
    };
    assert_eq!(next_status(&mut changes).await, Some(expected.clone()));
    let metadata = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(PublishedFrame::Metadata(metadata)) = output.recv().await
                && metadata.status.is_some()
            {
                break metadata;
            }
        }
    })
    .await
    .expect("metadata for viewers");
    assert_eq!(metadata.status, Some(expected));
    assert!(metadata.is_valid());
    session.close().await.expect("close");
}

#[tokio::test]
async fn a_message_reaches_an_agent_that_works_but_not_one_that_asks_a_person() {
    let (asking, mut changes, _root) = shell(
        "printf '\\033]7501;state=blocked:kind=permission:app=claude-code\\007'; exec /bin/cat",
    )
    .await;
    next_status(&mut changes).await;
    let refused = asking.message(Bytes::from_static(b"hello")).await;
    assert_eq!(
        refused.expect_err("asks").to_string(),
        agent_asks().to_string()
    );
    asking.close().await.expect("close");

    let (working, mut changes, _root) =
        shell("printf '\\033]7501;state=working:app=claude-code\\007'; exec /bin/cat").await;
    next_status(&mut changes).await;
    let mut view = working.subscribe().await.expect("view");
    working
        .message(Bytes::from_static(b"hello from Ana"))
        .await
        .expect("message");
    wait_text(&mut view, b"hello from Ana").await;
    working.close().await.expect("close");

    let (plain, _changes, _root) = shell("exec /bin/cat").await;
    let refused = plain.message(Bytes::from_static(b"hello")).await;
    assert_eq!(refused.expect_err("no agent").to_string(), NO_AGENT);
    plain.close().await.expect("close");
}

#[tokio::test]
async fn a_program_that_ends_while_it_works_leaves_no_status() {
    let (session, mut changes, _root) = shell(
        "set -m; /bin/sh -c \"printf '\\033]7501;state=working:progress=40\\007'; sleep 1\"; exec /bin/cat",
    )
    .await;
    assert_eq!(
        next_status(&mut changes)
            .await
            .map(|status| (status.state, status.progress)),
        Some((ProgramState::Working, Some(40)))
    );
    assert_eq!(next_status(&mut changes).await, None);
    session.close().await.expect("close");
}

async fn next_context(changes: &mut mpsc::Receiver<SessionChange>) -> Option<TerminalContext> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(SessionChange::Context { context, .. }) = changes.recv().await {
                break context;
            }
        }
    })
    .await
    .expect("context change")
}

#[tokio::test]
async fn the_contexts_of_a_job_end_when_the_shell_is_in_front_again() {
    let (session, mut changes, _root) = shell(
        "set -m; /bin/sh -c \"printf '\\033]3008;start=ssh;type=remote;targethost=build\\007'; sleep 1\"; exec /bin/cat",
    )
    .await;
    let mut output = session.output();
    let place = Some(ContextPlace {
        kind: PlaceKind::Remote,
        name: "build".to_owned(),
    });
    assert_eq!(
        next_context(&mut changes).await,
        Some(TerminalContext {
            place: place.clone(),
            root: false,
        })
    );
    let metadata = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(PublishedFrame::Metadata(metadata)) = output.recv().await
                && metadata.context.is_some()
            {
                break metadata;
            }
        }
    })
    .await
    .expect("metadata for viewers");
    assert_eq!(metadata.context.and_then(|context| context.place), place);
    assert_eq!(next_context(&mut changes).await, None);
    session.close().await.expect("close");
}

async fn next_prompt(changes: &mut mpsc::Receiver<SessionChange>) -> bool {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(SessionChange::Prompt { prompt, .. }) = changes.recv().await {
                break prompt;
            }
        }
    })
    .await
    .expect("prompt change")
}

#[tokio::test]
async fn a_command_runs_only_while_the_shell_is_at_its_prompt() {
    let root = tempfile::tempdir().expect("temp cwd");
    let (changes, mut changes_receiver) = mpsc::channel(128);
    let session = TerminalSession::spawn(
        Uuid::now_v7(),
        Uuid::now_v7(),
        PathBuf::from("/bin/sh"),
        vec!["-i".to_owned()],
        kodosi_os::fs::canonicalize(root.path()).expect("canonical cwd"),
        None,
        None,
        Vec::new(),
        Default::default(),
        CanvasHandle::spawn(
            Uuid::now_v7(),
            &std::env::temp_dir(),
            crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1),
        ),
        SessionChat::alone(),
        watch::channel(TerminalLook::Dark).1,
        std::env::temp_dir().join(Uuid::now_v7().to_string()),
        changes,
    )
    .await
    .expect("interactive shell");
    assert!(next_prompt(&mut changes_receiver).await);

    let subscription = session.subscribe().await.expect("subscribe");
    session
        .input(
            subscription.connection_id,
            Bytes::from_static(b": half typed "),
        )
        .expect("input");
    session
        .run("printf '\\033]7501;state=done:msg=UmFu\\007'".to_owned())
        .await
        .expect("run at the prompt");
    assert_eq!(
        next_status(&mut changes_receiver)
            .await
            .and_then(|status| status.message),
        Some("Ran".to_owned())
    );

    session
        .run("sleep 30".to_owned())
        .await
        .expect("start a program");
    assert!(!next_prompt(&mut changes_receiver).await);
    assert!(session.run("printf no".to_owned()).await.is_err());
    session.close().await.expect("close");
    drop(session);
}

#[tokio::test]
async fn a_terminal_shows_the_screen_it_starts_with_above_its_program() {
    let root = tempfile::tempdir().expect("temp cwd");
    let (changes, _changes) = mpsc::channel(128);
    let session = TerminalSession::spawn(
        Uuid::now_v7(),
        Uuid::now_v7(),
        PathBuf::from("/bin/sh"),
        vec!["-c".to_owned(), "printf 'now\\n'; exec /bin/cat".to_owned()],
        kodosi_os::fs::canonicalize(root.path()).expect("canonical cwd"),
        None,
        None,
        b"\x1b[1mbefore\x1b[0m\r\n".to_vec(),
        Default::default(),
        CanvasHandle::spawn(
            Uuid::now_v7(),
            &std::env::temp_dir(),
            crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1),
        ),
        SessionChat::alone(),
        watch::channel(TerminalLook::Dark).1,
        std::env::temp_dir().join(Uuid::now_v7().to_string()),
        changes,
    )
    .await
    .expect("real shell");
    let text = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let text = session.read(true).await.expect("text");
            if text.contains("now") {
                break text;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("program output");
    session.close().await.expect("close");
    drop(session);
    assert_eq!(text, "before\nnow");
}

async fn interactive_shell() -> (
    TerminalSession,
    mpsc::Receiver<SessionChange>,
    tempfile::TempDir,
) {
    let (program, arguments) = if Path::new("/bin/zsh").exists() {
        ("/bin/zsh", vec!["-f".to_owned(), "-i".to_owned()])
    } else {
        ("/bin/bash", vec!["--norc".to_owned(), "-i".to_owned()])
    };
    let root = tempfile::tempdir().expect("temp cwd");
    let (changes, receiver) = mpsc::channel(128);
    let session = TerminalSession::spawn(
        Uuid::now_v7(),
        Uuid::now_v7(),
        PathBuf::from(program),
        arguments,
        kodosi_os::fs::canonicalize(root.path()).expect("canonical cwd"),
        None,
        None,
        Vec::new(),
        Default::default(),
        CanvasHandle::spawn(
            Uuid::now_v7(),
            &std::env::temp_dir(),
            crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1),
        ),
        SessionChat::alone(),
        watch::channel(TerminalLook::Dark).1,
        std::env::temp_dir().join(Uuid::now_v7().to_string()),
        changes,
    )
    .await
    .expect("interactive shell");
    (session, receiver, root)
}

async fn line_ends_within(changes: &mut mpsc::Receiver<SessionChange>, within: Duration) -> bool {
    tokio::time::timeout(within, async {
        loop {
            match changes.recv().await {
                Some(SessionChange::LineEnded { .. }) => break true,
                Some(_) => {}
                None => break false,
            }
        }
    })
    .await
    .unwrap_or(false)
}

#[tokio::test]
async fn a_typed_line_ends_when_its_shell_waits_again_even_after_a_program_too_short_to_see() {
    let (session, mut changes, _root) = interactive_shell().await;
    session.start("true".to_owned()).expect("start line");
    assert!(line_ends_within(&mut changes, Duration::from_secs(10)).await);

    session
        .run("sleep 2".to_owned())
        .await
        .expect("run at the prompt");
    assert!(!line_ends_within(&mut changes, Duration::from_millis(1200)).await);
    assert!(line_ends_within(&mut changes, Duration::from_secs(10)).await);
    session.close().await.expect("close");
}

#[tokio::test]
async fn keys_typed_before_the_start_line_follow_it() {
    let (session, _changes, _root) = shell("sleep 0.5; stty raw -echo; exec /bin/cat").await;
    let mut subscription = session.subscribe().await.unwrap();
    session.start("START-LINE".to_owned()).unwrap();
    session
        .input(
            subscription.connection_id,
            Bytes::from_static(b"EARLY-KEYS"),
        )
        .unwrap();
    let received = wait_text(&mut subscription, b"EARLY-KEYS").await;
    let at = |text: &[u8]| {
        received
            .windows(text.len())
            .position(|window| window == text)
    };
    assert!(
        matches!((at(b"START-LINE"), at(b"EARLY-KEYS")), (Some(start), Some(early)) if start < early),
        "{received:?}"
    );
    session.close().await.unwrap();
}

#[tokio::test]
async fn metadata_notifications_follow_changes_not_idle_time() {
    let (session, _changes, _root) =
        shell(r#"stty -echo; while IFS= read -r title; do printf '\033]0;%s\007' "$title"; done"#)
            .await;
    let subscription = session.subscribe().await.unwrap();
    let mut output = session.output();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    while output.try_recv().is_ok() {}
    assert!(
        tokio::time::timeout(Duration::from_millis(150), output.recv())
            .await
            .is_err()
    );
    session
        .input(
            subscription.connection_id,
            Bytes::from_static(b"Changed title\n"),
        )
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if matches!(output.recv().await.unwrap(), PublishedFrame::Metadata(_)) {
                break;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        session
            .checkpoint(subscription.connection_id)
            .await
            .unwrap()
            .checkpoint
            .metadata
            .unwrap()
            .title
            .as_deref(),
        Some("Changed title")
    );
    session.close().await.unwrap();
}

#[tokio::test]
async fn the_viewers_learn_when_the_check_finds_that_this_computer_can_share_its_screen() {
    let services =
        crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1);
    let screen = services.screen.clone();
    let (session, _changes, _root) = shell_with("exec /bin/cat", services).await;
    let _subscription = session.subscribe().await.unwrap();
    let mut output = session.output();
    screen.found(true);
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match output.recv().await {
                Ok(PublishedFrame::Metadata(metadata)) if metadata.screen_available => break,
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("{error}"),
            }
        }
    })
    .await
    .expect("metadata that says the computer can share its screen");
    session.close().await.unwrap();
}

#[tokio::test]
async fn input_completion_waits_for_the_entire_pty_write() {
    let (session, _changes, root) = shell(
        "stty raw -echo; while [ ! -f ready ]; do sleep 0.01; done; printf READY; while [ ! -f read ]; do sleep 0.01; done; head -c 65536 > received; exec /bin/cat",
    )
    .await;
    let mut subscription = session.subscribe().await.unwrap();
    std::fs::write(root.path().join("ready"), b"").unwrap();
    wait_text(&mut subscription, b"READY").await;
    let bytes = Bytes::from(vec![b'x'; 65_536]);
    let completion = session.write_input(subscription.connection_id, bytes.clone());
    tokio::pin!(completion);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut completion)
            .await
            .is_err()
    );
    std::fs::write(root.path().join("read"), b"").unwrap();
    completion.await.unwrap();
    drop(subscription);
    tokio::time::timeout(Duration::from_secs(3), async {
        while std::fs::metadata(root.path().join("received")).map_or(0, |meta| meta.len()) != 65_536
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(std::fs::read(root.path().join("received")).unwrap(), bytes);
    session.close().await.unwrap();
}

#[tokio::test]
async fn input_stays_whole_and_in_order_when_its_caller_stops_waiting() {
    let (session, _changes, root) = shell(
        "stty raw -echo; while [ ! -f ready ]; do sleep 0.01; done; printf READY; while [ ! -f read ]; do sleep 0.01; done; head -c 65540 > received; exec /bin/cat",
    )
    .await;
    let mut subscription = session.subscribe().await.unwrap();
    std::fs::write(root.path().join("ready"), b"").unwrap();
    wait_text(&mut subscription, b"READY").await;
    let first = Bytes::from(vec![b'x'; 65_536]);
    let abandoned = session.write_input(subscription.connection_id, first.clone());
    assert!(
        tokio::time::timeout(Duration::from_millis(50), abandoned)
            .await
            .is_err()
    );
    std::fs::write(root.path().join("read"), b"").unwrap();
    session
        .write_input(subscription.connection_id, Bytes::from_static(b"tail"))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while std::fs::metadata(root.path().join("received")).map_or(0, |meta| meta.len()) != 65_540
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let mut expected = first.to_vec();
    expected.extend_from_slice(b"tail");
    assert_eq!(
        std::fs::read(root.path().join("received")).unwrap(),
        expected
    );
    drop(subscription);
    session.close().await.unwrap();
}

#[tokio::test]
async fn closing_a_view_rejects_its_pending_input_completion() {
    let (session, _changes, root) =
        shell("stty raw -echo; while [ ! -f ready ]; do sleep 0.01; done; printf READY; sleep 30")
            .await;
    let mut subscription = session.subscribe().await.unwrap();
    std::fs::write(root.path().join("ready"), b"").unwrap();
    wait_text(&mut subscription, b"READY").await;
    let completion =
        session.write_input(subscription.connection_id, Bytes::from(vec![b'x'; 65_536]));
    tokio::pin!(completion);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut completion)
            .await
            .is_err()
    );
    drop(subscription);
    assert!(completion.await.is_err());
    session.close().await.unwrap();
}

#[tokio::test]
async fn spinner_frames_of_one_title_are_published_once() {
    let (local, mut receiver, _root) = shell(
        r"printf '\033]0;⠂ Task\007'; sleep 0.1; printf '\033]0;⠄ Task\007'; sleep 0.1; printf '\033]0;⠆ Task\007'; sleep 0.1; printf '\033]0;✳ Task\007'; exec /bin/cat",
    )
    .await;
    let mut titles = Vec::new();
    tokio::time::timeout(Duration::from_secs(3), async {
        while titles.last().and_then(Option::as_deref) != Some("✳ Task") {
            match receiver.recv().await {
                Some(SessionChange::Title { title, .. }) => titles.push(title),
                Some(_) => {}
                None => break,
            }
        }
    })
    .await
    .expect("the idle title");
    assert_eq!(titles.len(), 2, "{titles:?}");
    let first = titles[0].as_deref().unwrap();
    assert!(
        crate::terminal::title_spins(first) && first.ends_with(" Task"),
        "{titles:?}"
    );
    local.close().await.expect("closed");
}

#[tokio::test]
async fn a_pasted_picture_is_kept_once_and_its_path_and_those_of_files_go_in_as_the_program_asked()
{
    let (session, _changes, _root) = shell(
        r"stty raw -echo
printf '\033[?2004hPASTE-READY'
exec /bin/cat",
    )
    .await;
    let mut subscription = session.subscribe().await.expect("subscribe");
    wait_text(&mut subscription, b"PASTE-READY").await;
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(70_000, 5);
    let picture = Picture::new(Bytes::from(bytes.clone())).expect("picture");
    session
        .paste(Paste::Picture(picture.clone()))
        .await
        .expect("pasted picture");
    let echoed = wait_text(&mut subscription, b"\x1b[201~").await;
    let start = echoed
        .windows(6)
        .position(|window| window == b"\x1b[200~")
        .expect("bracketed paste")
        + 6;
    let end = start
        + echoed[start..]
            .windows(6)
            .position(|window| window == b"\x1b[201~")
            .expect("end of the paste");
    let path = PathBuf::from(std::str::from_utf8(&echoed[start..end]).expect("pasted path"));
    assert_eq!(
        path.file_name().and_then(|name| name.to_str()),
        Some(picture.clone().into_file().name.as_str())
    );
    assert_eq!(std::fs::read(&path).expect("saved picture"), bytes);
    session
        .paste(Paste::Picture(picture))
        .await
        .expect("pasted again");
    wait_text(&mut subscription, path.to_str().expect("path").as_bytes()).await;
    session
        .paste(Paste::Files(vec![
            PathBuf::from("/work/A plan.md"),
            PathBuf::from("/work/notes.txt"),
        ]))
        .await
        .expect("pasted files");
    wait_text(
        &mut subscription,
        b"\x1b[200~/work/A\\ plan.md /work/notes.txt\x1b[201~",
    )
    .await;
    session.close().await.expect("close");
    assert!(
        path.exists(),
        "the files outlive the terminal: a session that comes back after a restart of the host keeps them"
    );
}
