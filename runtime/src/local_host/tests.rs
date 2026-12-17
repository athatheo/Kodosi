use super::*;

#[tokio::test]
async fn a_short_write_can_split_the_length_header_or_terminal_text() {
    let text = "hello 👋".as_bytes();
    let (mut writer, input) = tokio::io::duplex(3);
    let send = async {
        write_data(&mut writer, 17, text).await.unwrap();
        write_input(&mut writer, b"\x03").await.unwrap();
    };
    let receive = async {
        let mut reader = FrameReader::new(input);
        assert!(matches!(
            read_terminal(&mut reader).await.unwrap(),
            TerminalFrame::Data { bytes, sequence: 17 } if bytes == text
        ));
        assert_eq!(read_frame(&mut reader).await.unwrap(), [INPUT, 3]);
    };
    tokio::join!(send, receive);
}

#[tokio::test]
async fn cancelling_reads_at_any_pair_of_cuts_preserves_both_frames() {
    use futures_util::FutureExt as _;

    let payload = b"hello";
    let mut wire = Vec::new();
    write_frame(&mut wire, payload).await.unwrap();
    let first_frame = wire.len();
    write_frame(&mut wire, b"next").await.unwrap();
    for first in 0..first_frame {
        for second in first..first_frame {
            let (mut writer, input) = tokio::io::duplex(wire.len());
            let mut reader = FrameReader::new(input);
            for part in [&wire[..first], &wire[first..second]] {
                writer.write_all(part).await.unwrap();
                assert!(read_frame(&mut reader).now_or_never().is_none());
            }
            writer.write_all(&wire[second..]).await.unwrap();
            drop(writer);
            assert_eq!(read_frame(&mut reader).await.unwrap(), payload);
            assert_eq!(read_frame(&mut reader).await.unwrap(), b"next");
        }
    }
}

#[tokio::test]
async fn a_host_names_itself_to_another_version_and_stops_for_it() {
    let (_storage, root, handle) = hosted(HostKind::Background).await;
    let root = kodosi_os::fs::canonicalize(&root).unwrap();
    let mut stream = kodosi_os::ipc::connect(&endpoint(&root).unwrap())
        .await
        .unwrap();
    let older = json!({"version":VERSION - 1,"root":root_identity(&root),"sessionId":null});
    write_json(&mut stream, &older).await.unwrap();
    let welcome: Welcome = read_json(&mut FrameReader::new(&mut stream)).await.unwrap();
    assert!(welcome.error.is_some());
    assert_eq!(welcome.terminals, 0);
    assert_eq!(
        welcome.host,
        Some(HostDescription {
            pid: std::process::id(),
            kind: HostKind::Background
        })
    );
    write_json(
        &mut stream,
        &ClientRequest::Stop {
            force: false,
            update: false,
        },
    )
    .await
    .unwrap();
    let reply: Value = read_json(&mut FrameReader::new(&mut stream)).await.unwrap();
    assert_eq!(reply["kind"], "stopping");
    tokio::time::timeout(Duration::from_secs(10), handle.stopped())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_client_names_an_older_host() {
    let storage = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(storage.path()).unwrap();
    let mut listener = kodosi_os::ipc::Listener::bind(&endpoint(&root).unwrap())
        .await
        .unwrap();
    let host = tokio::spawn(async move {
        let mut stream = listener.accept().await.unwrap();
        let hello: Hello = read_json(&mut FrameReader::new(&mut stream)).await.unwrap();
        assert_eq!(hello.version, VERSION);
        let welcome = Welcome {
            version: VERSION - 1,
            error: Some("local runtime protocol mismatch".into()),
            host: Some(HostDescription {
                pid: 42,
                kind: HostKind::Foreground,
            }),
            terminals: 2,
            ..Welcome::default()
        };
        write_json(&mut stream, &welcome).await.unwrap();
    });
    assert!(matches!(
        Client::connect(&root, ClientKind::App).await,
        Err(Error::HostOutdated {
            kind: HostKind::Foreground,
            pid: 42,
            sessions: 2
        })
    ));
    host.await.unwrap();
}

async fn hosted(kind: HostKind) -> (tempfile::TempDir, PathBuf, RuntimeHandle) {
    let storage = tempfile::tempdir().unwrap();
    let mut config =
        crate::Config::isolated(&kodosi_os::fs::canonicalize(storage.path()).unwrap()).unwrap();
    config.host = kind;
    let root = config.data_root.clone();
    let handle = crate::start(config).await.unwrap();
    (storage, root, handle)
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_verified_app_connection_answers_the_questions_of_sharing() {
    let (_storage, root, handle) = hosted(HostKind::Background).await;
    async fn answer_sharing(root: &Path, kind: ClientKind) -> (Option<String>, Option<String>) {
        let mut client = Client::connect(root, kind).await.unwrap();
        let scope = client.initial_events[0].clone();
        let request = Uuid::now_v7().to_string();
        client
            .command(json!({"type":"sharing.answer","requestId":request,"approvalId":Uuid::now_v7(),
                "allow":true,"accountUserId":scope["accountUserId"],"accountEpoch":scope["accountEpoch"]}))
            .await
            .unwrap();
        let heard = loop {
            let frame = client.next().await.unwrap();
            if frame["event"]["requestId"] == request.as_str() {
                break frame["event"].clone();
            }
        };
        (
            heard["type"].as_str().map(str::to_owned),
            heard["message"].as_str().map(str::to_owned),
        )
    }
    for kind in [ClientKind::App, ClientKind::Command] {
        assert_eq!(
            answer_sharing(&root, kind).await,
            (
                Some("sharing.error".into()),
                Some("Only the Kodosi app can allow sharing.".into()),
            )
        );
    }
    #[cfg(target_os = "macos")]
    {
        let (app, _) = serve_into(claim_app(&root).unwrap().unwrap(), true).await;
        assert_eq!(
            answer_sharing(&root, ClientKind::App).await,
            (
                Some("sharing.error".into()),
                Some("This request has already ended.".into()),
            )
        );
        app.shutdown().await;
    }
    handle.shutdown().await;
}

async fn serve_into(
    claim: AppClaim,
    accept: bool,
) -> (LocalServer, tokio::sync::mpsc::UnboundedReceiver<Value>) {
    let (sender, received) = tokio::sync::mpsc::unbounded_channel();
    let server = serve_activations(claim, move |bytes| {
        sender
            .send(serde_json::from_slice(&bytes).unwrap())
            .unwrap();
        accept
    })
    .await
    .unwrap();
    (server, received)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_label_cannot_resume_a_paused_window() {
    let (_storage, root, handle) = hosted(HostKind::Background).await;
    let mut client = Client::connect(&root, ClientKind::App).await.unwrap();
    let scope = client.initial_events[0].clone();
    let request = Uuid::now_v7().to_string();
    client
        .command(json!({
            "type": "canvas.request", "sessionId": Uuid::now_v7(), "requestId": request,
            "accountUserId": scope["accountUserId"], "accountEpoch": scope["accountEpoch"],
            "request": { "type": "desktop", "intent": { "do": "resume", "run": Uuid::now_v7(), "generation": 2 } }
        }))
        .await
        .unwrap();
    loop {
        let frame = client.next().await.unwrap();
        if frame["requestId"] == request.as_str() {
            assert_eq!(frame["kind"], "rejected");
            break;
        }
        assert_ne!(frame["event"]["requestId"], request.as_str());
    }
    #[cfg(target_os = "macos")]
    {
        let (app, _) = serve_into(claim_app(&root).unwrap().unwrap(), true).await;
        assert!(desktop::belongs_to(&root, Some(std::process::id()), "app").await);
        assert!(desktop::connect(&root).await.is_some());
        app.shutdown().await;
        assert!(desktop::connect(&root).await.is_none());
    }
    handle.shutdown().await;
}

#[tokio::test]
async fn one_app_claims_a_folder_and_later_launches_hand_it_their_request() {
    let root = tempfile::tempdir().unwrap();
    let claim = claim_app(root.path()).unwrap().unwrap();
    assert!(claim_app(root.path()).unwrap().is_none());
    let (server, mut received) = serve_into(claim, true).await;
    let activation = json!({ "route": "kodosi://project/abc", "token": "xdg-token" });
    let mut delivered = activation.clone();
    delivered["appVersion"] = json!(crate::PRODUCT_VERSION);
    for _ in 0..2 {
        let forwarded = forward_activation(root.path(), &activation, Duration::from_secs(5))
            .await
            .unwrap();
        assert!(matches!(forwarded, Forwarded::Delivered));
        assert_eq!(received.recv().await.unwrap(), delivered);
    }
    server.shutdown().await;
    assert!(claim_released(root.path()).await);
}

async fn claim_released(root: &Path) -> bool {
    for _ in 0..100 {
        if claim_app(root).unwrap().is_some() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

#[tokio::test]
async fn a_closing_owner_leaves_requests_unanswered_until_its_claim_passes_on() {
    let root = tempfile::tempdir().unwrap();
    let (server, mut received) = serve_into(claim_app(root.path()).unwrap().unwrap(), false).await;
    let launch = {
        let root = root.path().to_owned();
        tokio::spawn(async move {
            forward_activation(&root, &json!({ "route": null }), Duration::from_secs(5)).await
        })
    };
    assert_eq!(
        received.recv().await.unwrap(),
        json!({ "route": null, "appVersion": crate::PRODUCT_VERSION })
    );
    server.shutdown().await;
    assert!(matches!(
        launch.await.unwrap().unwrap(),
        Forwarded::Claimed(_)
    ));
}

#[tokio::test]
async fn activations_from_another_version_or_of_another_shape_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let (server, mut received) = serve_into(claim_app(root.path()).unwrap().unwrap(), true).await;
    let endpoint =
        role_endpoint(&kodosi_os::fs::canonicalize(root.path()).unwrap(), "app").unwrap();
    for request in [
        json!({ "version": 2, "activation": {} }),
        json!({ "version": 1, "activation": "kodosi://project/abc" }),
    ] {
        let mut stream = kodosi_os::ipc::connect(&endpoint).await.unwrap();
        write_json(&mut stream, &request).await.unwrap();
        let reply: Value = read_json(&mut FrameReader::new(stream)).await.unwrap();
        assert_eq!(reply, json!({ "version": 1, "accepted": false }));
    }
    for activation in [
        json!("kodosi://project/abc"),
        json!({ "pad": "x".repeat(MAX_ACTIVATION_BYTES) }),
    ] {
        assert!(matches!(
            forward_activation(root.path(), &activation, Duration::from_secs(1)).await,
            Err(Error::Invalid(_))
        ));
    }
    server.shutdown().await;
    assert!(received.try_recv().is_err());
}
#[test]
fn a_started_host_gets_the_session_environment_and_this_commands_settings() {
    let pairs = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(name, value)| {
                (
                    std::ffi::OsString::from(name),
                    std::ffi::OsString::from(value),
                )
            })
            .collect::<Vec<_>>()
    };
    let session = pairs(&[
        ("PATH", "/usr/bin"),
        ("SESSION_ONLY", "1"),
        ("KODOSI_DATA_ROOT", "/session"),
    ]);
    let own = pairs(&[
        ("PATH", "/agent/bin"),
        ("GH_TOKEN", "fake"),
        ("KODOSI_DATA_ROOT", "/isolated"),
        ("KODOSI__BACKEND__API", "http://127.0.0.1:5180"),
    ]);
    assert_eq!(
        client::host_environment(session, own),
        pairs(&[
            ("PATH", "/usr/bin"),
            ("SESSION_ONLY", "1"),
            ("KODOSI_DATA_ROOT", "/isolated"),
            ("KODOSI__BACKEND__API", "http://127.0.0.1:5180"),
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn a_restarting_host_waits_for_the_previous_writer_and_keeps_exclusive_access() {
    let storage = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(storage.path()).unwrap();
    for delay in [Duration::ZERO, LOCK_RETRY / 2, LOCK_RETRY, LOCK_RETRY * 3] {
        let held = lock_root(&root).unwrap();
        let release = async {
            tokio::time::sleep(delay).await;
            drop(held);
        };
        let (acquired, ()) = tokio::join!(biased; lock_data_root(&root), release);
        let acquired = acquired.unwrap();
        assert!(matches!(lock_root(&root), Err(Error::HostBusy(_))));
        drop(acquired);
    }
}
