use super::*;
use std::sync::Arc;
use tokio::time::{Instant, timeout};

#[cfg(unix)]
const SHELL: &str = "/bin/sh";
#[cfg(windows)]
const SHELL: &str = "cmd.exe";
#[cfg(all(unix, feature = "host"))]
const ROOT: &str = "/";
#[cfg(all(windows, feature = "host"))]
const ROOT: &str = r"C:\";

struct TestRuntime {
    handle: RuntimeHandle,
    _storage: tempfile::TempDir,
}

impl TestRuntime {
    async fn new() -> Self {
        let storage = tempfile::tempdir().unwrap();
        let mut config =
            Config::isolated(&kodosi_os::fs::canonicalize(storage.path()).unwrap()).unwrap();
        config.initial_shell = Some(SHELL.to_owned());
        let handle = start(config).await.unwrap();
        Self {
            handle,
            _storage: storage,
        }
    }

    async fn shutdown(&self) {
        self.handle.shutdown().await;
    }

    #[cfg(feature = "host")]
    async fn send(&self, command: Command) {
        let events = self.handle.snapshot().await.unwrap();
        let event = events.first().unwrap();
        self.handle
            .try_send(CommandEnvelope {
                account_user_id: event.account_user_id.clone(),
                account_epoch: event.account_epoch,
                computer: None,
                command,
            })
            .unwrap();
    }

    #[cfg(feature = "host")]
    async fn create(&self) -> (Uuid, Uuid) {
        let (_, mut events) = self.handle.observe().await.unwrap();
        let request = Uuid::now_v7().to_string();
        self.send(Command::CreateSession {
            request_id: request.clone(),
            name: "Test terminal".to_owned(),
            working_dir: None,
            project_id: None,
            resume: None,
            branch: None,
            worktrees: None,
            command: None,
            agent: None,
            prompt: None,
            like: None,
            size: None,
        })
        .await;
        let entry = created(&mut events, &request).await;
        (
            Uuid::parse_str(entry["id"].as_str().unwrap()).unwrap(),
            Uuid::parse_str(entry["incarnationId"].as_str().unwrap()).unwrap(),
        )
    }
}

#[cfg(feature = "host")]
async fn created(events: &mut broadcast::Receiver<Event>, request: &str) -> Value {
    timeout(Duration::from_secs(10), async {
        let mut sessions = Value::Null;
        loop {
            let event = serde_json::to_value(events.recv().await.unwrap()).unwrap();
            assert_ne!(event["type"], "session.error", "{event}");
            if event["type"] == "sessions.snapshot" {
                sessions = event["sessions"].clone();
            }
            if event["type"] == "session.result" && event["requestId"] == request {
                return sessions
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|entry| entry["id"] == event["sessionId"])
                    .cloned()
                    .unwrap();
            }
        }
    })
    .await
    .unwrap()
}

impl Drop for TestRuntime {
    fn drop(&mut self) {
        let handle = self.handle.clone();
        tokio::spawn(async move {
            handle.shutdown().await;
        });
    }
}

#[cfg(all(unix, feature = "host"))]
async fn receive_text(subscription: &mut Subscription, wanted: &[u8]) -> Vec<u8> {
    timeout(Duration::from_secs(10), async {
        let mut received = Vec::new();
        while !received.windows(wanted.len()).any(|part| part == wanted) {
            let frame = subscription
                .data
                .recv()
                .await
                .expect("terminal output stream");
            received.extend_from_slice(&frame.bytes);
        }
        received
    })
    .await
    .expect("terminal output timeout")
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminal_on_a_new_branch_keeps_its_folder_until_it_closes_unchanged() {
    async fn start(runtime: &TestRuntime, folder: &Path, branch: &str) -> Value {
        let (_, mut events) = runtime.handle.observe().await.unwrap();
        let request = Uuid::now_v7().to_string();
        runtime
            .send(Command::CreateSession {
                request_id: request.clone(),
                name: branch.to_owned(),
                working_dir: Some(folder.to_string_lossy().into_owned()),
                project_id: None,
                resume: None,
                branch: Some(branch.to_owned()),
                worktrees: None,
                command: None,
                agent: None,
                prompt: None,
                like: None,
                size: None,
            })
            .await;
        created(&mut events, &request).await
    }
    let root = tempfile::tempdir().unwrap();
    let folder = kodosi_os::fs::canonicalize(root.path())
        .unwrap()
        .join("Project");
    std::fs::create_dir(&folder).unwrap();
    for arguments in [
        vec!["init", "--quiet"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "First",
        ],
    ] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&folder)
            .args(arguments)
            .status()
            .unwrap();
        assert!(status.success());
    }
    let runtime = TestRuntime::new().await;
    let entry = start(&runtime, &folder, "trial").await;
    let branch_folder = folder.with_file_name("Project-trial");
    assert_eq!(
        entry["workingDir"],
        branch_folder.to_string_lossy().as_ref()
    );
    assert_eq!(entry["repository"], true);
    assert!(branch_folder.join(".git").exists());

    runtime
        .send(Command::CloseSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: entry["id"].as_str().unwrap().to_owned(),
            expected_runtime_incarnation_id: entry["incarnationId"].as_str().unwrap().to_owned(),
        })
        .await;
    timeout(Duration::from_secs(12), async {
        while branch_folder.exists() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();

    start(&runtime, &folder, "open").await;
    let open_folder = folder.with_file_name("Project-open");
    assert!(open_folder.exists());
    runtime.shutdown().await;
    assert!(open_folder.exists());
    drop(runtime);
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_login_does_not_block_local_terminal_or_runtime_observation() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let received = Arc::new(tokio::sync::Notify::new());
    let signal = Arc::clone(&received);
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        signal.notify_one();
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(socket);
    });
    let storage = tempfile::tempdir().unwrap();
    let mut config =
        Config::isolated(&kodosi_os::fs::canonicalize(storage.path()).unwrap()).unwrap();
    config.initial_shell = Some("/bin/sh".to_owned());
    config.oidc_issuer = format!("http://{address}");
    let runtime = TestRuntime {
        handle: start(config).await.unwrap(),
        _storage: storage,
    };
    let (session, incarnation) = runtime.create().await;
    let mut terminal = runtime.handle.subscribe_terminal(session).await.unwrap();
    runtime
        .send(Command::Login {
            browser: None,
            language: None,
            request_id: Uuid::now_v7().to_string(),
        })
        .await;
    timeout(Duration::from_secs(3), received.notified())
        .await
        .unwrap();
    let (_, _) = timeout(Duration::from_millis(500), runtime.handle.observe())
        .await
        .expect("login blocked registry")
        .unwrap();
    runtime
        .handle
        .input(
            session,
            incarnation,
            terminal.connection_id,
            Bytes::from_static(b"printf 'during-%s\\n' login\n"),
        )
        .unwrap();
    receive_text(&mut terminal, b"during-login").await;
    timeout(Duration::from_secs(12), runtime.shutdown())
        .await
        .expect("shutdown waited for login HTTP timeout");
    drop(runtime);
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stale_epoch_creates_nothing_and_hears_why() {
    let runtime = TestRuntime::new().await;
    let (snapshot, mut events) = runtime.handle.observe().await.unwrap();
    let scope = &snapshot[0];
    let stale = Uuid::now_v7().to_string();
    runtime
        .handle
        .try_send(CommandEnvelope {
            account_user_id: scope.account_user_id.clone(),
            account_epoch: scope.account_epoch + 1,
            computer: None,
            command: Command::CreateSession {
                request_id: stale.clone(),
                name: "stale".to_owned(),
                working_dir: None,
                project_id: None,
                resume: None,
                branch: None,
                worktrees: None,
                command: None,
                agent: None,
                prompt: None,
                like: None,
                size: None,
            },
        })
        .unwrap();
    runtime
        .handle
        .try_send(CommandEnvelope {
            account_user_id: scope.account_user_id.clone(),
            account_epoch: scope.account_epoch,
            computer: None,
            command: Command::ListSessions {
                request_id: Uuid::now_v7().to_string(),
            },
        })
        .unwrap();
    timeout(Duration::from_secs(2), async {
        let mut refused = false;
        loop {
            let event = events.recv().await.unwrap();
            if event.event.kind() == "session.error" {
                assert_eq!(event.event.request_id(), Some(stale.as_str()));
                assert_eq!(event.recipient, Some(runtime.handle.consumer()));
                refused = true;
            }
            if event.event.kind() == "sessions.snapshot" {
                assert!(refused);
                break;
            }
        }
    })
    .await
    .unwrap();
    let snapshot = runtime.handle.snapshot().await.unwrap();
    let sessions = snapshot
        .iter()
        .find(|event| event.event.kind() == "sessions.snapshot")
        .unwrap();
    assert_eq!(
        serde_json::to_value(sessions).unwrap()["sessions"],
        serde_json::json!([])
    );
    runtime.shutdown().await;
    drop(runtime);
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_retry_is_exact_and_does_not_launch_a_second_process() {
    let runtime = TestRuntime::new().await;
    let command = Command::CreateSession {
        request_id: Uuid::now_v7().to_string(),
        name: "same".to_owned(),
        working_dir: None,
        project_id: None,
        resume: None,
        branch: None,
        worktrees: None,
        command: None,
        agent: None,
        prompt: None,
        like: None,
        size: None,
    };
    runtime.send(command.clone()).await;
    runtime.send(command.clone()).await;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let events = runtime.handle.snapshot().await.unwrap();
        let sessions = serde_json::to_value(
            events
                .iter()
                .find(|event| event.event.kind() == "sessions.snapshot")
                .unwrap(),
        )
        .unwrap();
        if sessions["sessions"].as_array().unwrap().len() == 1 {
            break;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (_, mut events) = runtime.handle.observe().await.unwrap();
    runtime.send(command).await;
    timeout(Duration::from_secs(2), async {
        loop {
            if events.recv().await.unwrap().event.kind() == "session.result" {
                break;
            }
        }
    })
    .await
    .unwrap();
    let snapshot = runtime.handle.snapshot().await.unwrap();
    let sessions = snapshot
        .iter()
        .find(|event| event.event.kind() == "sessions.snapshot")
        .unwrap();
    assert_eq!(
        serde_json::to_value(sessions).unwrap()["sessions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    runtime.shutdown().await;
    drop(runtime);
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generic_terminal_command_cannot_bypass_subscription_admission() {
    let runtime = TestRuntime::new().await;
    let (session, incarnation) = runtime.create().await;
    let snapshot = runtime.handle.snapshot().await.unwrap();
    let error = runtime
        .handle
        .try_send(CommandEnvelope {
            account_user_id: snapshot[0].account_user_id.clone(),
            account_epoch: snapshot[0].account_epoch,
            computer: None,
            command: Command::Focus {
                request_id: Uuid::now_v7().to_string(),
                session_id: session.to_string(),
                expected_runtime_incarnation_id: incarnation.to_string(),
                client_id: Uuid::now_v7().to_string(),
                subscription_generation: 1,
                returning: false,
            },
        })
        .unwrap_err();
    assert!(matches!(error, Error::Invalid(_)));
    runtime.shutdown().await;
    drop(runtime);
}

pub(super) fn registry_fixture() -> (Runtime, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let config = Config::isolated(&kodosi_os::fs::canonicalize(root.path()).unwrap()).unwrap();
    let project_seen = project_seen::ProjectSeen::load(&config.data_root);
    let faces = faces::Faces::load(&config.data_root);
    let order = order::Order::load(&config.data_root);
    let wakes = wake::Wakes::load(&config.data_root);
    let network = BackendClient::new(BackendConfig {
        api_url: config.backend_url.clone(),
        issuer: config.oidc_issuer.clone(),
        client_id: config.oidc_client_id.clone(),
        scopes: config.oidc_scopes.clone(),
        data_root: config.data_root.clone(),
        secret_service: config.secret_service.clone(),
        isolated: config.isolated,
    })
    .unwrap();
    let scope = Scope {
        user: None,
        epoch: 0,
        network_generation: network.generation(),
    };
    let (events, _) = broadcast::channel(256);
    let (changes, _) = mpsc::channel(128);
    #[cfg(feature = "host")]
    let launcher = Arc::new(crate::agents::Launcher::load(
        &config.data_root,
        &config.home,
        &commands::shell(&config),
    ));
    #[cfg(feature = "host")]
    let dosi_shown = dosi_canvas::Kept::load(&config.data_root);
    (
        Runtime {
            pipes: HashMap::new(),
            messages: HashMap::new(),
            coming: pictures::Coming::new(&config.data_root),
            direct: HashMap::new(),
            #[cfg(feature = "host")]
            services: crate::canvas::CanvasServices::new(
                &config.data_root,
                true,
                watch::channel(None).1,
            ),
            #[cfg(feature = "host")]
            links: crate::chat::Links::unserved(),
            #[cfg(feature = "host")]
            dosi: crate::dosi::Engine::load(
                &config.data_root,
                &config.home,
                Arc::new(crate::dosi::Installed {
                    launcher: Arc::clone(&launcher),
                    shell: commands::shell(&config),
                    home: config.home.clone(),
                }),
            )
            .0,
            #[cfg(not(feature = "host"))]
            dosi: crate::dosi::Viewer::load(&config.data_root).0,
            notes: crate::notes::Notebook::load(&config.data_root, true),
            #[cfg(feature = "host")]
            launcher,
            #[cfg(feature = "host")]
            recent: crate::folders::Recent::load(&config.data_root),
            #[cfg(feature = "host")]
            restore: restore::Restore::load(&config.data_root),
            #[cfg(feature = "host")]
            look: look::HostLook::load(&config.data_root),
            #[cfg(feature = "host")]
            power: power::Power::unheld(&config.data_root),
            #[cfg(feature = "host")]
            mentions: messages::Mentions::default(),
            #[cfg(feature = "host")]
            agent_changes: changes::AgentChanges::default(),
            #[cfg(feature = "host")]
            restart: restart::Restart::default(),
            person: Some("Ana".to_owned()),
            #[cfg(feature = "host")]
            config,
            network,
            events,
            scope,
            #[cfg(feature = "host")]
            local: HashMap::new(),
            #[cfg(feature = "host")]
            creating: HashMap::new(),
            listed: HashMap::new(),
            remotes: HashMap::new(),
            starting: HashMap::new(),
            connections: HashMap::new(),
            opening: HashMap::new(),
            views: HashMap::new(),
            reconnect: HashMap::new(),
            typing: HashMap::new(),
            inputs: 0,
            unsent: HashMap::new(),
            details: session_details::Details::new(watch::channel(0).0),
            #[cfg(feature = "host")]
            dosi_canvas: None,
            #[cfg(feature = "host")]
            meeting: None,
            #[cfg(feature = "host")]
            dosi_shown,
            dosi_canvases_told: Vec::new(),
            dosi_watch: dosi::Watch::default(),
            #[cfg(feature = "host")]
            dosi_live: watch::channel(0).0,
            #[cfg(feature = "talk")]
            talk: talk::Talks::new(Arc::default()),
            link_connects: 0,
            next_reconnects: Instant::now(),
            pausing: None,
            online: true,
            consumers: HashMap::new(),
            leaving: FuturesUnordered::new(),
            approvals: BTreeMap::new(),
            lane: sharing::Lane::default(),
            #[cfg(feature = "host")]
            terminals_owner: None,
            #[cfg(feature = "host")]
            sign_in_origin: None,
            #[cfg(feature = "host")]
            publishing: BTreeSet::new(),
            #[cfg(feature = "host")]
            retiring: BTreeSet::new(),
            unpublishing: BTreeSet::new(),
            administering: BTreeSet::new(),
            jobs: JoinSet::new(),
            changes,
            initializing: false,
            auth_pending: false,
            latest_auth: None,
            cached_events: BTreeMap::new(),
            catalog: std::sync::Mutex::default(),
            answers: std::sync::Mutex::new(HashMap::new()),
            host: Some(crate::HostKind::Background),
            visible: HashMap::new(),
            attention: attention::Attention::default(),
            unread: unread::UnreadMarks::default(),
            project_latest: HashMap::new(),
            project_seen,
            project_unread: unread::UnreadMarks::default(),
            project_looked: BTreeSet::new(),
            faces,
            order,
            wakes,
        },
        root,
    )
}

fn remote_session(id: Uuid, incarnation_id: Uuid) -> RemoteSession {
    RemoteSession {
        id,
        incarnation_id,
        name: "Remote".to_owned(),
        owner_user_id: Uuid::now_v7().to_string(),
        owner_name: "Friend".to_owned(),
        host_device_id: "other-device".to_owned(),
        host_name: "Other computer".to_owned(),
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

fn changes_of(runtime: &mut Runtime) -> mpsc::Receiver<SessionChange> {
    let (changes, receiver) = mpsc::channel(128);
    runtime.changes = changes;
    receiver
}

async fn loop_fixture() -> (Runtime, tempfile::TempDir, mpsc::Receiver<SessionChange>) {
    let (mut runtime, root) = registry_fixture();
    drop(runtime.network.initialize().await);
    let changes = changes_of(&mut runtime);
    (runtime, root, changes)
}

async fn start_loop(
    mut runtime: Runtime,
    changes: mpsc::Receiver<SessionChange>,
) -> (mpsc::Sender<Request>, tokio::task::JoinHandle<()>) {
    while runtime.jobs.join_next().await.is_some() {}
    let (requests, receiver) = mpsc::channel(COMMAND_CAPACITY);
    let network_events = runtime.network.events();
    let (_dosi, dosi) = mpsc::channel(1);
    let looping = tokio::spawn(Box::pin(runtime.run(
        receiver,
        changes,
        network_events,
        dosi,
        #[cfg(feature = "host")]
        None,
    )));
    (requests, looping)
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_device_gets_answers_only_to_the_choices_of_a_new_terminal() {
    let runtime = TestRuntime::new().await;
    let caller = runtime.handle.command_client(Origin::Device);
    let asked = Uuid::now_v7().to_string();
    let answer = caller
        .answer_call(json!({"type":"folders.list","requestId":asked}))
        .await;
    assert_eq!(answer["type"], "folders.result", "{answer}");
    assert_eq!(answer["requestId"], asked.as_str());
    assert!(answer["folders"]["folders"].is_array());
    for (request, refused) in [
        (
            json!({"type":"session.list","requestId":asked}),
            "session.error",
        ),
        (
            json!({"type":"folders.list","requestId":asked,"later":true}),
            "folders.error",
        ),
    ] {
        let answer = caller.answer_call(request).await;
        assert_eq!(
            (answer["type"].as_str(), answer["requestId"].as_str()),
            (Some(refused), Some(asked.as_str()))
        );
    }
    drop(caller);
    runtime.shutdown().await;
    drop(runtime);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_goes_lets_go_of_the_terminals_that_it_opened_at_once() {
    let (mut runtime, _root, changes) = loop_fixture().await;
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![remote.clone()]);
    let (client, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    let (_view, _updates) = open_shown(&mut runtime, &remote, client, &lifetime).await;
    let terminal = runtime.connections[&remote.id].clone();
    let shows = CommandEnvelope {
        account_user_id: runtime.scope.user.clone(),
        account_epoch: runtime.scope.epoch,
        computer: None,
        command: Command::Visible {
            request_id: Uuid::now_v7().to_string(),
            session_ids: vec![remote.id.to_string()],
            watching: true,
            on_screen: false,
        },
    };
    let mut events = runtime.events.subscribe();
    let (requests, looping) = start_loop(runtime, changes).await;
    requests
        .send(Request::Command {
            envelope: shows,
            consumer: client,
            lifetime: lifetime.clone(),
            origin: Origin::App,
        })
        .await
        .unwrap();
    while events.recv().await.unwrap().recipient != Some(client) {}
    lifetime.cancel();
    timeout(Duration::from_millis(100), async {
        while !terminal.is_closed() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the terminal is let go");
    looping.abort();
}

#[tokio::test]
async fn a_stream_of_document_parts_leaves_room_for_the_requests_of_its_client() {
    let (mut runtime, _root) = registry_fixture();
    let mut events = runtime.events.subscribe();
    let (user, epoch) = (runtime.scope.user.clone(), runtime.scope.epoch);
    let envelope = |command| CommandEnvelope {
        account_user_id: user.clone(),
        account_epoch: epoch,
        computer: None,
        command,
    };
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    let pipe = Uuid::now_v7().to_string();
    for _ in 0..=MAX_ANSWERS {
        let part = Command::DocumentSend {
            request_id: Uuid::now_v7().to_string(),
            pipe: pipe.clone(),
            more: false,
            data: String::new(),
        };
        runtime.command(&envelope(part), consumer, lifetime.clone(), Origin::App);
    }
    let visible = Command::Visible {
        request_id: Uuid::now_v7().to_string(),
        session_ids: Vec::new(),
        watching: true,
        on_screen: false,
    };
    runtime.command(&envelope(visible), consumer, lifetime, Origin::App);
    let answers: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|event| (event.event.kind(), event.recipient))
        .collect();
    assert_eq!(answers, [("session.result", Some(consumer))]);
    assert!(runtime.answers().is_empty());
}

#[tokio::test]
async fn dosi_reaches_the_new_account_only_after_the_app_can_accept_its_events() {
    for initializing in [false, true] {
        let (mut runtime, _root) = registry_fixture();
        runtime.initializing = initializing;
        let user = Uuid::now_v7().to_string();
        let mut events = runtime.events.subscribe();
        runtime.network.assume_identity(crate::network::Identity {
            user_id: user.clone(),
            device_id: "phone".to_owned(),
            display_name: "You".to_owned(),
            enrolled: true,
        });
        for reconnecting in [false, true] {
            if reconnecting {
                runtime.scope.network_generation = runtime.network.generation().wrapping_sub(1);
            }
            runtime.network_event(BackendEvent {
                generation: runtime.network.generation(),
                user_id: Some(user.clone()),
                event: runtime.network.ready_event(&user, true),
            });
            let mut ready = None;
            let mut snapshots = 0;
            while let Ok(event) = events.try_recv() {
                match event.event.kind() {
                    "auth.ready" => ready = Some(event.account_epoch),
                    "dosi.snapshot" => {
                        assert_eq!(event.account_user_id.as_ref(), Some(&user));
                        assert_eq!(Some(event.account_epoch), ready);
                        snapshots += 1;
                    }
                    _ => {}
                }
            }
            assert_eq!(snapshots, 1);
        }
    }
}

#[tokio::test]
async fn an_app_that_fell_behind_gets_the_whole_state_again_also_after_an_account_change() {
    let (mut runtime, _root) = registry_fixture();
    let mut events = runtime.events.subscribe();
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    let resync = CommandEnvelope {
        account_user_id: Some("an account that went away".to_owned()),
        account_epoch: runtime.scope.epoch + 1,
        computer: None,
        command: Command::Resync {
            request_id: Uuid::now_v7().to_string(),
        },
    };
    runtime.command(&resync, consumer, lifetime, Origin::App);
    let heard: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|event| (event.event.kind(), event.recipient, event.account_epoch))
        .collect();
    let snapshot: Vec<_> = runtime
        .snapshot_events()
        .unwrap()
        .iter()
        .map(|event| (event.event.kind(), Some(consumer), runtime.scope.epoch))
        .chain([("app.result", Some(consumer), runtime.scope.epoch)])
        .collect();
    assert_eq!(heard, snapshot);
    assert!(heard.iter().any(|(kind, ..)| *kind == "sessions.snapshot"));
}

#[cfg(feature = "talk")]
#[tokio::test]
async fn catching_up_preserves_the_last_talk_update_and_recovers_a_missed_hangup() {
    use crate::protocol::EventBody;
    let (mut runtime, root) = registry_fixture();
    let line = Arc::new(TalkLine::default());
    line.play_through(Arc::new(|_, _| {}));
    runtime.talk = talk::Talks::new(line);
    let recovered = |runtime: &Runtime| {
        runtime
            .snapshot_events()
            .unwrap()
            .into_iter()
            .find_map(|event| match event.event {
                EventBody::TalkState { talk, .. } => Some(talk),
                _ => None,
            })
    };
    for _ in 0..2 {
        runtime
            .talk_command(&Command::TalkStart {
                request_id: Uuid::now_v7().to_string(),
                device: None,
                models: root.path().display().to_string(),
            })
            .unwrap();
        assert_eq!(recovered(&runtime), None);
        runtime.talk_input(TalkInput::Words {
            done: String::new(),
            pending: "hello".to_owned(),
            from: 0.0,
            to: 0.5,
            settled: false,
        });
        assert_eq!(recovered(&runtime).flatten().unwrap().words, "hello");
        runtime.talk_end(None);
        assert_eq!(recovered(&runtime), Some(None));
    }
}

struct OpenDocument {
    pipe: Uuid,
    consumer: Uuid,
    lifetime: CancellationToken,
    events: mpsc::Receiver<Event>,
}

pub(super) const ANA: Option<&str> = Some("ana");

pub(super) fn session(id: &str, fields: Value) -> SessionEntry {
    let mut entry = json!({
        "id": id, "kind": "remote", "connectionState": "connected", "ownerUserId": "ana",
        "hostDeviceId": "studio",
    });
    if let (Some(entry), Value::Object(fields)) = (entry.as_object_mut(), fields) {
        entry.extend(fields);
    }
    listed_session(entry)
}

pub(super) fn listed_session(fields: Value) -> SessionEntry {
    let mut entry = json!({
        "id": Uuid::nil(), "incarnationId": Uuid::nil(), "kind": "local", "name": "Build",
        "isOwner": true, "status": "running", "connectionState": "local", "prompt": false,
        "repository": false, "working": false, "sharedWith": [], "attention": false,
        "unread": false, "connectedUsers": [], "hidden": false, "look": "dark",
        "shownFace": "terminal",
    });
    if let (Some(entry), Value::Object(fields)) = (entry.as_object_mut(), fields) {
        entry.extend(fields);
    }
    serde_json::from_value(entry).unwrap()
}

fn as_client(runtime: &Runtime, command: Command) -> CommandEnvelope {
    CommandEnvelope {
        account_user_id: runtime.scope.user.clone(),
        account_epoch: runtime.scope.epoch,
        computer: None,
        command,
    }
}

fn open_pipe(runtime: &mut Runtime, session: Uuid, key: &str) -> OpenDocument {
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    let (own, events) = mpsc::channel(64);
    runtime.direct.insert(consumer, own);
    let pipe = Uuid::now_v7();
    let open = Command::DocumentOpen {
        request_id: Uuid::now_v7().to_string(),
        session_id: session.to_string(),
        pipe: pipe.to_string(),
        key: key.to_owned(),
    };
    runtime.command(
        &as_client(runtime, open),
        consumer,
        lifetime.clone(),
        Origin::App,
    );
    OpenDocument {
        pipe,
        consumer,
        lifetime,
        events,
    }
}

async fn attempt_finished(runtime: &mut Runtime) {
    while !opens_pipe(runtime).await {}
}

async fn opens_pipe(runtime: &mut Runtime) -> bool {
    let job = runtime.jobs.join_next().await.unwrap().unwrap();
    let document = matches!(job.completion, Completion::Document { .. });
    runtime.complete(job);
    document
}

async fn pipe_opened(
    requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>,
) -> mpsc::Sender<Vec<u8>> {
    loop {
        if let crate::network::TestRemoteRequest::PipeOpen { frames, .. } =
            requests.recv().await.unwrap()
        {
            return frames;
        }
    }
}

async fn pipe_part(requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>) -> Bytes {
    loop {
        if let crate::network::TestRemoteRequest::PipeData { part, .. } =
            requests.recv().await.unwrap()
        {
            return part;
        }
    }
}

async fn pipe_ended(runtime: &mut Runtime, changes: &mut mpsc::Receiver<SessionChange>) {
    loop {
        let change = changes.recv().await.unwrap();
        if matches!(change, SessionChange::PipeEnded { .. }) {
            runtime.change(change);
            return;
        }
    }
}

async fn heard(document: &mut OpenDocument) -> Event {
    document.events.recv().await.unwrap()
}

struct RemoteChat {
    pipe: OpenDocument,
    requests: mpsc::Receiver<crate::network::TestRemoteRequest>,
    frames: mpsc::Sender<Vec<u8>>,
    changes: mpsc::Receiver<SessionChange>,
    _view: (Subscription, mpsc::Sender<crate::network::RemoteUpdate>),
}

async fn open_chat(runtime: &mut Runtime) -> RemoteChat {
    let changes = changes_of(runtime);
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (view, mut requests, updates) = open_view(runtime, &remote).await;
    let mut pipe = open_pipe(runtime, remote.id, crate::chat::CHAT_PIPE);
    attempt_finished(runtime).await;
    let frames = pipe_opened(&mut requests).await;
    assert_eq!(heard(&mut pipe).await.event.kind(), "document.opened");
    RemoteChat {
        pipe,
        requests,
        frames,
        changes,
        _view: (view, updates),
    }
}

async fn send_message(
    runtime: &mut Runtime,
    chat: &OpenDocument,
    (id, picture): (&str, &str),
    requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>,
) -> (String, String, Vec<u8>) {
    use base64::Engine as _;
    let request = Uuid::now_v7().to_string();
    let send = Command::ChatSend {
        destination: Uuid::now_v7().to_string(),
        request_id: request.clone(),
        pipe: chat.pipe.to_string(),
        message_id: id.to_owned(),
        text: "What is on it?".to_owned(),
        prompt_for: None,
        pictures: vec![picture.to_owned()],
        files: Vec::new(),
    };
    runtime.command(
        &as_client(runtime, send),
        chat.consumer,
        chat.lifetime.clone(),
        Origin::App,
    );
    complete_next_job(runtime).await;
    let mut frame = Vec::new();
    loop {
        frame.extend_from_slice(&pipe_part(requests).await);
        if let Ok(crate::chat::ChatRequest::Send { id, pictures, .. }) =
            serde_json::from_slice(&frame)
        {
            let picture = base64::engine::general_purpose::STANDARD
                .decode(&pictures[0])
                .unwrap();
            return (request, id, picture);
        }
    }
}

fn sent(id: &str, refusal: Option<crate::text::Text>) -> Vec<u8> {
    serde_json::to_vec(&crate::chat::ChatFrame::Sent {
        id: id.to_owned(),
        refusal,
    })
    .unwrap()
}

async fn chat_answer(events: &mut broadcast::Receiver<Event>, request: &str) -> Value {
    loop {
        let event = events.recv().await.unwrap();
        if event.event.request_id() == Some(request) {
            let mut event = serde_json::to_value(event).unwrap();
            crate::text::render(&mut event, crate::text::Language::English);
            return event;
        }
    }
}

#[tokio::test]
async fn a_saved_prompt_is_bound_to_the_chosen_session_incarnation() {
    let (mut runtime, _root) = registry_fixture();
    let mut chat = open_chat(&mut runtime).await;
    let recipient = runtime
        .remotes
        .values()
        .next()
        .unwrap()
        .incarnation_id
        .clone();
    let destination = Uuid::now_v7().to_string();
    let send = |incarnation_id| Command::ChatSend {
        destination: destination.clone(),
        request_id: Uuid::now_v7().to_string(),
        pipe: chat.pipe.pipe.to_string(),
        message_id: "note".into(),
        text: "  one\n  two ".into(),
        prompt_for: Some(crate::protocol::PromptRecipient {
            agent: crate::agents::Agent::Copilot,
            incarnation_id,
        }),
        pictures: Vec::new(),
        files: Vec::new(),
    };
    assert!(matches!(
        runtime.send_to_chat(&send(Uuid::now_v7().to_string())),
        Err(Error::Stale)
    ));
    assert!(chat.requests.try_recv().is_err());
    runtime.send_to_chat(&send(recipient)).unwrap();
    let frame = pipe_part(&mut chat.requests).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&frame).unwrap(),
        json!({
            "do":"send", "destination":destination, "id":"note", "promptFor":"copilot", "text":"  one\n  two "
        })
    );
}

#[tokio::test]
async fn a_message_leaves_without_where_its_photo_was_taken_and_its_app_hears_what_the_chat_did() {
    use crate::terminal::picture_fixtures::{PHOTO, assert_bare};
    let (mut runtime, root) = registry_fixture();
    let RemoteChat {
        pipe: mut chat,
        mut requests,
        frames,
        mut changes,
        _view,
    } = open_chat(&mut runtime).await;
    let photo = root.path().join("photo.jpg");
    std::fs::write(&photo, PHOTO).unwrap();
    let photo = photo.to_string_lossy().into_owned();
    let mut events = runtime.events.subscribe();

    let (request, taken, sent_photo) =
        send_message(&mut runtime, &chat, ("a", &photo), &mut requests).await;
    assert_eq!(taken, "a");
    assert_bare(
        PHOTO,
        &crate::terminal::Picture::new(sent_photo.into()).unwrap(),
    );
    frames.send(sent(&taken, None)).await.unwrap();
    runtime.change(changes.recv().await.unwrap());
    assert_eq!(
        chat_answer(&mut events, &request).await["type"],
        "chat.result"
    );

    let (request, refused, _) =
        send_message(&mut runtime, &chat, ("b", &photo), &mut requests).await;
    let away = text!("The agent takes no messages now. Send it again once it is back.");
    frames
        .send(sent(&refused, Some(away.clone())))
        .await
        .unwrap();
    runtime.change(changes.recv().await.unwrap());
    let refusal = chat_answer(&mut events, &request).await;
    assert_eq!(refusal["type"], "chat.error");
    assert_eq!(refusal["message"], away.to_string());
    assert!(
        chat.events.try_recv().is_err(),
        "the app hears no frame of the answers"
    );

    let (request, _, _) = send_message(&mut runtime, &chat, ("c", &photo), &mut requests).await;
    drop(frames);
    pipe_ended(&mut runtime, &mut changes).await;
    runtime.expire_messages();
    assert_eq!(
        chat_answer(&mut events, &request).await["message"],
        "Kodosi does not know whether the message arrived. Look at the chat before you send it again."
    );

    runtime.keep_pipes();
    attempt_finished(&mut runtime).await;
    pipe_opened(&mut requests).await;
    for id in ["c", "d"] {
        let (_, sent, _) = send_message(&mut runtime, &chat, (id, &photo), &mut requests).await;
        assert_eq!(
            sent, id,
            "the app says which message it sends again, and which is new"
        );
    }

    let mut send = serde_json::to_value(as_client(
        &runtime,
        Command::ChatSend {
            destination: Uuid::now_v7().to_string(),
            request_id: Uuid::now_v7().to_string(),
            pipe: chat.pipe.to_string(),
            message_id: "x".repeat(crate::chat::MOST_MESSAGE_ID + 1),
            text: "Keep this id".to_owned(),
            prompt_for: None,
            pictures: Vec::new(),
            files: Vec::new(),
        },
    ))
    .unwrap();
    assert!(
        serde_json::from_value::<CommandEnvelope>(send.clone()).is_err(),
        "a message id is short"
    );
    send["messageId"] = json!("e");
    assert!(serde_json::from_value::<CommandEnvelope>(send).is_ok());
}

#[tokio::test]
async fn a_pasted_picture_leaves_without_where_it_was_taken_and_with_its_pixels() {
    use crate::terminal::picture_fixtures::{LOCATED, PHOTO, assert_bare};
    let (mut runtime, root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    for (name, picture) in [("photo.jpg", PHOTO), ("located.png", LOCATED)] {
        let path = root.path().join(name);
        std::fs::write(&path, picture).unwrap();
        let paste = Command::Picture {
            request_id: Uuid::now_v7().to_string(),
            session_id: remote.id.to_string(),
            expected_runtime_incarnation_id: remote.incarnation_id.to_string(),
            path: path.to_string_lossy().into_owned(),
        };
        runtime.command(
            &as_client(&runtime, paste),
            Uuid::now_v7(),
            CancellationToken::new(),
            Origin::App,
        );
        let (sent, reply) = loop {
            if let crate::network::TestRemoteRequest::File { file, reply, .. } =
                requests.recv().await.expect("the picture")
            {
                break (file, reply);
            }
        };
        assert_bare(
            picture,
            &crate::terminal::Picture::new(sent.bytes).expect("a picture"),
        );
        reply.send(Ok(None)).unwrap();
        complete_next_job(&mut runtime).await;
    }
}

#[tokio::test]
async fn a_dosi_upload_only_uses_the_chosen_owners_canvas_and_wont_join_a_replacement_chat() {
    let (mut runtime, root) = registry_fixture();
    let mut remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let device = Uuid::now_v7().to_string();
    remote.host_device_id.clone_from(&device);
    let owner = Uuid::now_v7().to_string();
    runtime.scope.user = Some(owner.clone());
    let _changes = changes_of(&mut runtime);
    let path = root.path().join("chosen.txt");
    std::fs::write(&path, "selected file").unwrap();
    let send = Command::DosiSend {
        request_id: Uuid::now_v7().to_string(),
        text: "Read this.".into(),
        context: None,
        device: Some(device),
        pictures: vec![],
        files: vec![path.to_string_lossy().into_owned()],
    };
    remote.dosi = true;
    let mut friend = remote.clone();
    friend.owner_user_id = Uuid::now_v7().to_string();
    remote.owner_user_id = owner;
    let (link, mut dosi_requests, _updates) =
        crate::network::test_remote_connection(remote.clone());
    runtime.connections.insert(
        remote.id,
        crate::terminal::RemoteTerminal::spawn(link, runtime.changes.clone()),
    );
    runtime.replace_remotes(vec![friend]);
    assert!(
        runtime.dosi_command(&send).is_err(),
        "never upload to a friend's computer"
    );
    remote.dosi = false;
    runtime.replace_remotes(vec![remote.clone()]);
    assert!(
        runtime.dosi_command(&send).is_err(),
        "never upload into an ordinary terminal"
    );
    remote.dosi = true;
    runtime.replace_remotes(vec![remote.clone()]);
    let mut events = runtime.events.subscribe();
    runtime.command(
        &as_client(&runtime, send.clone()),
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::App,
    );
    let (file, reply) = timeout(Duration::from_secs(5), async {
        loop {
            if let crate::network::TestRemoteRequest::File {
                file, to, reply, ..
            } = dosi_requests.recv().await.unwrap()
            {
                assert_eq!(to, crate::network::FileUse::Dosi);
                break (file, reply);
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(&file.bytes[..], b"selected file");
    runtime.dosi.renew(&mut crate::dosi::Output::default());
    reply.send(Ok(Some(file.sha256()))).unwrap();
    complete_next_job(&mut runtime).await;
    let error = timeout(Duration::from_secs(5), async {
        loop {
            let event = events.recv().await.unwrap();
            if let crate::EventBody::DosiError {
                request_id,
                message,
                ..
            } = event.event
                && request_id == send.request_id()
            {
                break message;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(error, Error::Stale.text());
}

#[tokio::test]
async fn pasted_files_go_to_a_session_of_another_computer_one_after_the_other_a_photo_without_where_it_was_taken()
 {
    let (mut runtime, root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let files = [
        ("A plan.md", &b"# Plan"[..]),
        ("photo.jpg", crate::terminal::picture_fixtures::PHOTO),
    ];
    let paths = files
        .iter()
        .map(|(name, bytes)| {
            let path = root.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        })
        .collect();
    let paste = Command::Files {
        request_id: Uuid::now_v7().to_string(),
        session_id: remote.id.to_string(),
        expected_runtime_incarnation_id: remote.incarnation_id.to_string(),
        paths,
    };
    runtime.command(
        &as_client(&runtime, paste),
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::App,
    );
    for (index, (name, bytes)) in files.into_iter().enumerate() {
        let (file, to, following, reply) = loop {
            if let crate::network::TestRemoteRequest::File {
                file,
                to,
                following,
                reply,
            } = requests.recv().await.expect("the file")
            {
                break (file, to, following, reply);
            }
        };
        assert_eq!(
            (file.name.as_str(), to, following),
            (name, crate::network::FileUse::Paste, index > 0)
        );
        if name == "photo.jpg" {
            crate::terminal::picture_fixtures::assert_bare(
                bytes,
                &crate::terminal::Picture::new(file.bytes).expect("a picture"),
            );
        } else {
            assert_eq!(&file.bytes[..], bytes);
        }
        reply.send(Ok(None)).unwrap();
    }
}

#[tokio::test]
async fn a_message_sent_again_while_it_waits_goes_once_and_its_last_request_hears_the_chat() {
    let (mut runtime, root) = registry_fixture();
    let RemoteChat {
        pipe: chat,
        mut requests,
        frames,
        mut changes,
        _view,
    } = open_chat(&mut runtime).await;
    let photo = root.path().join("photo.jpg");
    std::fs::write(&photo, crate::terminal::picture_fixtures::PHOTO).unwrap();
    let photo = photo.to_string_lossy().into_owned();
    let mut events = runtime.events.subscribe();
    let (_, id, _) = send_message(&mut runtime, &chat, ("a", &photo), &mut requests).await;

    let again = Uuid::now_v7().to_string();
    let send = Command::ChatSend {
        destination: Uuid::now_v7().to_string(),
        request_id: again.clone(),
        pipe: chat.pipe.to_string(),
        message_id: id.clone(),
        text: "What is on it?".to_owned(),
        prompt_for: None,
        pictures: vec![photo],
        files: Vec::new(),
    };
    runtime.command(
        &as_client(&runtime, send),
        chat.consumer,
        chat.lifetime.clone(),
        Origin::App,
    );
    assert!(runtime.jobs.is_empty() && requests.try_recv().is_err());
    frames.send(sent(&id, None)).await.unwrap();
    runtime.change(changes.recv().await.unwrap());
    assert_eq!(
        chat_answer(&mut events, &again).await["type"],
        "chat.result"
    );
}

async fn watched(runtime: &mut Runtime, document: &OpenDocument) -> crate::video::VideoWatch {
    let (reply, watch) = oneshot::channel();
    runtime.watch_video(document.pipe, reply);
    watch.await.unwrap().unwrap()
}

fn picture(id: u32, kind: stream::FrameKind) -> Vec<u8> {
    stream::viewer::Frame {
        id,
        codec: stream::Codec::H264,
        kind,
        region: None,
        data: Bytes::from_static(&[0, 0, 0, 1, 0x65]),
    }
    .encode()
    .to_vec()
}

async fn said(requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>) -> Value {
    let part = pipe_part(requests).await;
    serde_json::from_slice(&part[1..]).unwrap()
}

fn acknowledged(id: u32) -> Value {
    serde_json::json!({ "type": "ack", "frame": id })
}

#[tokio::test(start_paused = true)]
async fn a_watched_video_acknowledges_each_frame_in_order_and_one_that_the_app_has_once_it_took_it()
{
    use crate::video::{Shown, Took};
    use stream::FrameKind::{Anchor, Delta, Key};
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let mut video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    assert_eq!(heard(&mut video).await.event.kind(), "document.opened");
    let state = b"\0{\"tabs\":[]}".to_vec();
    let sound = stream::sound::Packet {
        stream: 13,
        number: 2,
        opus: bytes::Bytes::from_static(&[0xf4, 0xff, 0xfe]),
    }
    .for_listener(13);
    for message in [
        picture(1, Key),
        sound.to_vec(),
        picture(2, Delta),
        picture(4, Delta),
        state.clone(),
        picture(5, Anchor),
    ] {
        frames.send(message).await.unwrap();
    }
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(1, Key).into()))
    );
    assert_eq!(watch.shown.recv().await, Some(Shown::Sound(sound)));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        std::iter::from_fn(|| requests.try_recv().ok())
            .all(|request| !matches!(request, crate::network::TestRemoteRequest::PipeData { .. })),
        "a frame that the app has is acknowledged only once its decoder took it"
    );
    watch.took.send(Took::Taken).await.unwrap();
    assert_eq!(said(&mut requests).await, acknowledged(1));
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(2, Delta).into()))
    );
    watch.took.send(Took::Taken).await.unwrap();
    assert_eq!(watch.shown.recv().await, Some(Shown::Message(state.into())));
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(5, Anchor).into())),
        "after the gap the anchor goes on, and the delta that the decoder cannot take does not"
    );
    watch.took.send(Took::Failed).await.unwrap();
    let mut told = Vec::new();
    for _ in 0..4 {
        told.push(said(&mut requests).await);
    }
    assert_eq!(
        told,
        [
            acknowledged(2),
            acknowledged(4),
            acknowledged(5),
            serde_json::json!({ "type": "keyframe" })
        ],
        "a decoder that cannot go on asks for a keyframe at once"
    );
    drop(frames);
}

#[tokio::test(start_paused = true)]
async fn a_video_keeps_each_acknowledgement_while_the_way_to_the_stream_is_full() {
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let _watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    let count: u32 = 400;
    let sending = tokio::spawn(async move {
        for id in 1..=count {
            frames
                .send(picture(id, stream::FrameKind::Delta))
                .await
                .unwrap();
        }
        frames
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut acknowledged = Vec::new();
    while acknowledged.last() != Some(&u64::from(count)) {
        let message = said(&mut requests).await;
        if message["type"] == "ack" {
            acknowledged.push(message["frame"].as_u64().unwrap());
        }
    }
    assert_eq!(
        acknowledged,
        (1..=u64::from(count)).collect::<Vec<_>>(),
        "a frame without an acknowledgement would be a loss to the host"
    );
    drop(sending.await);
}

#[tokio::test]
async fn closed_remote_is_not_reported_connected_and_old_close_cannot_replace_new_connection() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    let incarnation = Uuid::now_v7();
    let remote = remote_session(id, incarnation);
    let (old, _requests, _updates) = crate::network::test_remote_connection(remote.clone());
    runtime
        .connections
        .insert(id, RemoteTerminal::spawn(old, runtime.changes.clone()));
    let old_instance = runtime.connections[&id].instance_id;
    runtime.connections[&id].disconnect();
    runtime.replace_remotes(vec![remote.clone()]);
    assert_eq!(
        runtime.remotes[&id].connection_state,
        ConnectionState::Offline
    );
    assert!(!runtime.connections.contains_key(&id));
    let (new, _requests, _updates) = crate::network::test_remote_connection(remote);
    runtime
        .connections
        .insert(id, RemoteTerminal::spawn(new, runtime.changes.clone()));
    let new_instance = runtime.connections[&id].instance_id;
    runtime.change(SessionChange::RemoteClosed {
        id,
        incarnation,
        instance_id: old_instance,
        reason: crate::text::Text::plain("old connection"),
    });
    assert_eq!(runtime.connections[&id].instance_id, new_instance);
    runtime.connections[&id].disconnect();
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_completion_publishes_catalog_before_its_result_and_retry_checks_directory() {
    let runtime = TestRuntime::new().await;
    let (_, mut events) = runtime.handle.observe().await.unwrap();
    let request_id = Uuid::now_v7().to_string();
    let command = Command::CreateSession {
        request_id: request_id.clone(),
        name: "ordered".to_owned(),
        working_dir: None,
        project_id: None,
        resume: None,
        branch: None,
        worktrees: None,
        command: None,
        agent: None,
        prompt: None,
        like: None,
        size: None,
    };
    runtime.send(command).await;
    assert_eq!(created(&mut events, &request_id).await["name"], "ordered");
    runtime
        .send(Command::CreateSession {
            request_id: request_id.clone(),
            name: "ordered".to_owned(),
            working_dir: Some(ROOT.to_owned()),
            project_id: None,
            resume: None,
            branch: None,
            worktrees: None,
            command: None,
            agent: None,
            prompt: None,
            like: None,
            size: None,
        })
        .await;
    timeout(Duration::from_secs(2), async {
        loop {
            let event = serde_json::to_value(events.recv().await.unwrap()).unwrap();
            if event["type"] == "session.error" && event["requestId"] == request_id {
                break;
            }
        }
    })
    .await
    .unwrap();
    runtime.shutdown().await;
    drop(runtime);
}

fn first_snapshot() -> crate::network::RemoteUpdate {
    let mut terminal =
        ghostty_vt::Terminal::new(20, 4, ghostty_vt::TerminalPolicy::default()).unwrap();
    let snapshot = terminal
        .snapshot(crate::terminal::snapshot_limits(u64::MAX))
        .unwrap();
    crate::network::RemoteUpdate::Checkpoint {
        checkpoint: crate::terminal::Checkpoint::new(snapshot, false).unwrap(),
        next_sequence: 0,
    }
}

type RemoteState = (ConnectionState, SessionStatus, Option<crate::text::Text>);

fn remote_state(runtime: &Runtime, id: Uuid) -> RemoteState {
    let entry = &runtime.remotes[&id];
    (entry.connection_state, entry.status, entry.message.clone())
}

fn connected(runtime: &mut Runtime, id: Uuid, result: Result<RemoteConnection>) {
    let attempt = runtime.opening[&id].attempt;
    runtime.complete(Job {
        scope: runtime.scope.clone(),
        completion: Completion::Connected {
            id,
            attempt,
            result,
        },
    });
}

async fn open_view(
    runtime: &mut Runtime,
    remote: &RemoteSession,
) -> (
    Subscription,
    mpsc::Receiver<crate::network::TestRemoteRequest>,
    mpsc::Sender<crate::network::RemoteUpdate>,
) {
    let id = remote.id;
    runtime.replace_remotes(vec![remote.clone()]);
    runtime
        .apply_for_consumer(
            &Command::OpenRemote {
                request_id: Uuid::now_v7().to_string(),
                session_id: id.to_string(),
            },
            Uuid::now_v7(),
            CancellationToken::new(),
        )
        .unwrap();
    let (connection, mut requests, updates) =
        crate::network::test_remote_connection(remote.clone());
    connected(runtime, id, Ok(connection));
    assert_eq!(
        remote_state(runtime, id),
        (ConnectionState::Connected, SessionStatus::Running, None)
    );
    let view = runtime.connections[&id].subscribe();
    requests.recv().await.unwrap();
    updates.send(first_snapshot()).await.unwrap();
    (view.await.unwrap(), requests, updates)
}

#[test]
fn every_command_can_fail_with_an_answer_that_its_app_can_read() {
    for sample in crate::protocol::tests::commands() {
        let envelope: CommandEnvelope =
            serde_json::from_value(crate::protocol::tests::envelope(sample)).unwrap();
        let failed = answer(&envelope.command, Err(&Error::Busy));
        assert!(
            crate::protocol::EventBody::new(failed.clone()).is_ok(),
            "{failed}"
        );
    }
}

async fn complete_next_job(runtime: &mut Runtime) {
    let job = runtime.jobs.join_next().await.unwrap().unwrap();
    runtime.complete(job);
}

async fn complete_next_job_for_an_account_that_left(runtime: &mut Runtime) {
    let mut job = runtime.jobs.join_next().await.unwrap().unwrap();
    job.scope.epoch += 1;
    runtime.complete(job);
}

#[tokio::test]
async fn remote_demand_is_released_only_by_its_consumer() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    runtime.replace_remotes(vec![remote_session(id, Uuid::now_v7())]);
    let desktop = Uuid::now_v7();
    let cli = Uuid::now_v7();
    let cli_lifetime = CancellationToken::new();
    for (consumer, lifetime) in [
        (desktop, CancellationToken::new()),
        (cli, cli_lifetime.clone()),
    ] {
        runtime
            .apply_for_consumer(
                &Command::OpenRemote {
                    request_id: Uuid::now_v7().to_string(),
                    session_id: id.to_string(),
                },
                consumer,
                lifetime,
            )
            .unwrap();
    }
    runtime
        .apply_for_consumer(
            &Command::DisconnectRemote {
                session_id: id.to_string(),
                request_id: Uuid::now_v7().to_string(),
            },
            desktop,
            CancellationToken::new(),
        )
        .unwrap();
    assert!(runtime.reconnect.contains_key(&id));
    assert_eq!(runtime.views[&id].len(), 1);
    assert!(runtime.opening.contains_key(&id));
    cli_lifetime.cancel();
    runtime.prune_views();
    assert!(!runtime.views.contains_key(&id));
    assert!(!runtime.reconnect.contains_key(&id));
    assert!(!runtime.opening.contains_key(&id));
}

#[tokio::test]
async fn sessions_hosted_by_an_earlier_run_are_ended_instead_of_listed() {
    let (mut runtime, _root) = registry_fixture();
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled: true,
    });
    let mut orphan = remote_session(Uuid::now_v7(), Uuid::now_v7());
    orphan.host_device_id = "this-device".to_owned();
    orphan.owner_user_id = "owner".to_owned();
    let other = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![orphan.clone(), other.clone()]);
    assert!(!runtime.remotes.contains_key(&orphan.id));
    assert!(runtime.remotes.contains_key(&other.id));
    assert!(runtime.unpublishing.contains(&orphan.id));
    assert!(!runtime.unpublishing.contains(&other.id));
}

#[tokio::test]
async fn catalog_replacement_cancels_inflight_automatic_recovery() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    let incarnation = Uuid::now_v7();
    runtime.replace_remotes(vec![remote_session(id, incarnation)]);
    runtime.views.insert(
        id,
        HashMap::from([(Uuid::now_v7(), CancellationToken::new())]),
    );
    runtime.reconnect.insert(
        id,
        Reconnect {
            incarnation,
            failures: 0,
            next: Instant::now(),
            connected: None,
            failure: crate::diagnostics::Repeats::new(),
        },
    );
    runtime.reconnect_views();
    let cancellation = runtime.opening[&id].cancellation.clone();
    runtime.replace_remotes(vec![remote_session(id, Uuid::now_v7())]);
    assert!(cancellation.is_cancelled());
    assert!(!runtime.opening.contains_key(&id));
    assert!(!runtime.reconnect.contains_key(&id));
}

pub(super) fn sign_in(runtime: &mut Runtime, enrolled: bool) {
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled,
    });
    runtime.scope.user = Some("owner".to_owned());
}

#[tokio::test]
async fn a_known_empty_project_does_not_swallow_the_first_unread_post_after_restart() {
    let (mut runtime, root) = registry_fixture();
    sign_in(&mut runtime, true);
    let project = Uuid::now_v7().to_string();
    let unread = |runtime: &mut Runtime| {
        runtime.with_unread(json!({"projects":[{"id":project}]}))["projects"][0]["unread"] == true
    };
    runtime.content_changed(&json!({"projectId":project,"messages":[]}));
    runtime.project_seen.saved().await;
    runtime.project_seen = project_seen::ProjectSeen::load(&root.path().join("core"));
    let post = json!({"projectId":project,"messages":[{"position":1,"authorId":"ana"}]});
    runtime.content_changed(&post);
    assert!(unread(&mut runtime));
    runtime.see_project(&project, 1, true).unwrap();
    assert!(!unread(&mut runtime));

    runtime.scope.user = Some("another".to_owned());
    runtime.project_latest.clear();
    runtime.content_changed(&post);
    assert!(
        !unread(&mut runtime),
        "initial history belongs to the new account"
    );
    runtime.content_changed(
        &json!({"projectId":project,"messages":[{"position":2,"authorId":"ana"}]}),
    );
    assert!(unread(&mut runtime));
}

fn my_terminal(computer: &str) -> RemoteSession {
    RemoteSession {
        owner_user_id: "owner".to_owned(),
        owner_name: "You".to_owned(),
        host_device_id: computer.to_owned(),
        host_name: computer.to_owned(),
        ..remote_session(Uuid::now_v7(), Uuid::now_v7())
    }
}

fn details_from(runtime: &Runtime, computer: &str, details: Value) -> Job {
    let mut answer = json!({"type":"session.result","requestId":Uuid::now_v7().to_string(),
        "operation":"session.details","detailsVersion":7});
    answer["details"] = details;
    asked_computer(runtime, computer, Ok(answer))
}

fn asked_computer(runtime: &Runtime, computer: &str, result: Result<Value>) -> Job {
    Job {
        scope: runtime.scope.clone(),
        completion: Completion::SessionDetails {
            device: computer.to_owned(),
            result,
        },
    }
}

fn on_screen(runtime: &mut Runtime, app: Uuid, lifetime: &CancellationToken, shown: bool) {
    runtime.see(
        app,
        Shown {
            lifetime: lifetime.clone(),
            ids: BTreeSet::new(),
            watching: shown,
            on_screen: shown,
        },
    );
}

fn shown(runtime: &Runtime, remote: &RemoteSession) -> Option<String> {
    runtime
        .entries()
        .into_iter()
        .find(|entry| entry.id == remote.id.to_string())
        .and_then(|entry| entry.activity)
}

#[tokio::test]
async fn details_from_another_computer_fill_only_its_sessions_and_an_open_view_keeps_its_own() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let (api, web, desk) = (
        my_terminal("laptop"),
        my_terminal("laptop"),
        my_terminal("desk"),
    );
    let friends = RemoteSession {
        host_device_id: "laptop".to_owned(),
        ..remote_session(Uuid::now_v7(), Uuid::now_v7())
    };
    runtime.replace_remotes(vec![
        api.clone(),
        web.clone(),
        desk.clone(),
        friends.clone(),
    ]);
    on_screen(
        &mut runtime,
        Uuid::now_v7(),
        &CancellationToken::new(),
        true,
    );
    runtime.watch_details();
    runtime.jobs.shutdown().await;
    let folder =
        |runtime: &Runtime, remote: &RemoteSession| runtime.remotes[&remote.id].working_dir.clone();
    let fix = json!({"sessionId":api.id,"workingDir":"/srv/api","summary":"Fix the sign-in page"});
    for refused in [
        json!([{"sessionId":"api","workingDir":"/srv/api"}, fix.clone()]),
        json!([{"sessionId":api.id,"workingDir":"srv/api"}]),
        json!([{"sessionId":api.id,"workingDir":"/srv/a\u{0}pi"}]),
        json!([{"sessionId":api.id,"workingDir":format!("/{}", "a".repeat(4096))}]),
        json!([{"sessionId":api.id,"summary":"Fix the\u{200b} sign-in page"}]),
        json!([{"sessionId":api.id,"summary":"a".repeat(513)}]),
        json!([{"sessionId":api.id,"summary":"Fix the sign-in page","program":"vim"}]),
        json!(
            (0..MAX_SESSIONS)
                .map(|_| json!({"sessionId":Uuid::now_v7(),"workingDir":"/srv"}))
                .chain([fix])
                .collect::<Vec<_>>()
        ),
    ] {
        runtime.complete(details_from(&runtime, "laptop", refused));
        assert_eq!(
            (folder(&runtime, &api), shown(&runtime, &api)),
            (None, None)
        );
    }

    runtime.complete(details_from(
        &runtime,
        "laptop",
        json!([
            {"sessionId":api.id,"workingDir":"/srv/api","summary":"Fix the sign-in page","program":"claude"},
            {"sessionId":web.id,"workingDir":r"C:\srv\web","summary":"Write the release notes","program":"codex"},
            {"sessionId":desk.id,"workingDir":"/srv/desk","summary":"Tidy the desk"},
            {"sessionId":friends.id,"workingDir":"/home/friend","summary":"Plan the trip"},
        ]),
    ));
    assert_eq!(folder(&runtime, &api).as_deref(), Some("/srv/api"));
    assert_eq!(
        shown(&runtime, &api).as_deref(),
        Some("Fix the sign-in page")
    );
    assert_eq!(folder(&runtime, &web).as_deref(), Some(r"C:\srv\web"));
    assert_eq!(
        shown(&runtime, &web).as_deref(),
        Some("Write the release notes")
    );
    for other in [&desk, &friends] {
        assert_eq!(
            (folder(&runtime, other), shown(&runtime, other)),
            (None, None)
        );
    }

    runtime.complete(details_from(
        &runtime,
        "laptop",
        json!([{"sessionId":web.id,"summary":"Publish the release","program":"codex"}]),
    ));
    assert_eq!(folder(&runtime, &api).as_deref(), Some("/srv/api"));
    assert_eq!(
        shown(&runtime, &api),
        None,
        "a session that its computer shows nothing for now shows nothing here"
    );
    assert_eq!(
        shown(&runtime, &web).as_deref(),
        Some("Publish the release")
    );

    let (connection, _requests, _updates) = crate::network::test_remote_connection(web.clone());
    runtime.connections.insert(
        web.id,
        RemoteTerminal::spawn(connection, runtime.changes.clone()),
    );
    runtime.change(SessionChange::Metadata {
        id: web.id,
        incarnation: web.incarnation_id,
        instance_id: runtime.connections[&web.id].instance_id,
        metadata: crate::terminal::TerminalMetadata {
            directory: Some("/srv/web/docs".to_owned()),
            title: Some("Ship the release".to_owned()),
            program: Some("codex".to_owned()),
            ..Default::default()
        },
    });
    runtime.complete(details_from(
        &runtime,
        "laptop",
        json!([{"sessionId":web.id,"workingDir":"/srv/web","summary":"Publish the release","program":"codex"}]),
    ));
    assert_eq!(folder(&runtime, &web).as_deref(), Some("/srv/web/docs"));
    assert_eq!(shown(&runtime, &web).as_deref(), Some("Ship the release"));

    let mut events = runtime.events.subscribe();
    let mut list = |runtime: &mut Runtime, after: Option<u64>| {
        let list = Command::ListSessionDetails {
            request_id: Uuid::now_v7().to_string(),
            after,
        };
        runtime
            .expect_answer(&list, Uuid::now_v7(), CancellationToken::new())
            .unwrap();
        runtime.apply(&list).unwrap();
        std::iter::from_fn(|| events.try_recv().ok())
            .map(|event| serde_json::to_value(event).unwrap())
            .find(|event| event["requestId"] == list.request_id())
            .unwrap()
    };
    let answer = list(&mut runtime, None);
    assert_eq!(
        answer["details"],
        json!([]),
        "a device tells nothing about the sessions of other computers"
    );
    let version = answer["detailsVersion"].as_u64();
    let unchanged = list(&mut runtime, version);
    assert_eq!(
        (
            unchanged.get("details"),
            unchanged["detailsVersion"].as_u64()
        ),
        (None, version),
        "a device that has the details of this version gets none"
    );
}

#[tokio::test]
async fn only_the_owners_devices_offer_the_screen_and_only_of_a_computer_that_can_share_it() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let desktop = my_terminal("studio");
    let server = my_terminal("server");
    let friends = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let terminals = vec![desktop.clone(), server.clone(), friends.clone()];
    runtime.replace_remotes(terminals.clone());
    let _links = [(&desktop, true), (&server, false), (&friends, true)].map(
        |(terminal, screen_available)| {
            let (connection, requests, updates) =
                crate::network::test_remote_connection(terminal.clone());
            runtime.connections.insert(
                terminal.id,
                RemoteTerminal::spawn(connection, runtime.changes.clone()),
            );
            runtime.change(SessionChange::Metadata {
                id: terminal.id,
                incarnation: terminal.incarnation_id,
                instance_id: runtime.connections[&terminal.id].instance_id,
                metadata: crate::terminal::TerminalMetadata {
                    screen_available,
                    ..Default::default()
                },
            });
            (requests, updates)
        },
    );
    runtime.replace_remotes(terminals);
    runtime.jobs.shutdown().await;
    assert!(runtime.remotes[&desktop.id].shows_screen);
    assert!(
        !runtime.remotes[&server.id].shows_screen,
        "a computer that cannot share its screen, such as a server without a desktop"
    );
    assert!(
        !runtime.remotes[&friends.id].shows_screen,
        "the computer of a friend"
    );
}

fn know_friends(runtime: &mut Runtime, friends: &[(&str, &str, &str)]) {
    let friends = friends
        .iter()
        .map(|(id, handle, name)| {
            json!({"userId":id,"handle":handle,"displayName":name,
            "verified":true,"identityState":"fixed","inviteNeeded":false})
        })
        .collect::<Vec<_>>();
    runtime.cached_events.insert(
        "friends.snapshot".to_owned(),
        json!({"type":"friends.snapshot","friends":friends,"incoming":[],"outgoing":[],"blocked":[]}),
    );
}

fn signed(friends: &[(&str, &str)]) -> sharing::Friends {
    let mut list = crate::identity::friends::FriendList::new("owner");
    for (user, handle) in friends {
        list.friends.insert(
            (*user).to_owned(),
            crate::identity::friends::Friend {
                handle: (*handle).to_owned(),
                root: None,
                verified: false,
            },
        );
    }
    sharing::Friends {
        list,
        changed: BTreeSet::new(),
    }
}

fn joined(runtime: &mut Runtime, origin: Origin) -> (Uuid, CancellationToken) {
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    runtime.know_consumer(consumer, origin, &lifetime);
    (consumer, lifetime)
}

fn share(terminal: &RemoteSession, users: &[&str]) -> Command {
    Command::ShareSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: terminal.id.to_string(),
        expected_runtime_incarnation_id: terminal.incarnation_id.to_string(),
        user_ids: users.iter().map(|user| (*user).to_owned()).collect(),
        expected_user_ids: Some(terminal.shared_with.clone()),
    }
}

fn allow(approval: &Value, allow: bool) -> Command {
    Command::AnswerSharing {
        request_id: Uuid::now_v7().to_string(),
        approval_id: approval["approvalId"].as_str().unwrap().to_owned(),
        allow,
    }
}

fn heard_by(events: &mut broadcast::Receiver<Event>) -> Vec<(Option<Uuid>, Value)> {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter(|event| event.event.kind() != "sessions.snapshot")
        .map(|event| {
            let mut value = serde_json::to_value(&event).unwrap();
            crate::text::render(&mut value, crate::text::Language::English);
            (event.recipient, value)
        })
        .collect()
}

fn question(runtime: &Runtime, facts: &sharing::Facts, command: &Command) -> Option<[String; 4]> {
    match runtime.gate(command, Origin::Command, facts).unwrap() {
        sharing::Gate::Ask(question) => Some(
            [
                question.title,
                question.message,
                question.consent,
                question.confirm,
            ]
            .map(|text| text.to_string()),
        ),
        sharing::Gate::Open => None,
    }
}

fn asks(words: [&str; 4]) -> [String; 4] {
    words.map(str::to_owned)
}

fn attach(terminal: &RemoteSession, project: Uuid) -> Command {
    Command::AttachSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: terminal.id.to_string(),
        expected_runtime_incarnation_id: terminal.incarnation_id.to_string(),
        project_id: Some(project.to_string()),
    }
}

fn befriend(username: &str, accept: bool) -> Command {
    let (request_id, username) = (Uuid::now_v7().to_string(), username.to_owned());
    if accept {
        Command::AcceptFriend {
            username,
            request_id,
        }
    } else {
        Command::Befriend {
            username,
            request_id,
        }
    }
}

fn trust(username: &str) -> Command {
    Command::TrustFriend {
        username: username.to_owned(),
        request_id: Uuid::now_v7().to_string(),
    }
}

fn verify(username: &str, invite: String) -> Command {
    Command::VerifyFriend {
        username: username.to_owned(),
        invite,
        request_id: Uuid::now_v7().to_string(),
    }
}

fn verified(people: &[&str], listed: Vec<crate::network::ProjectMember>) -> sharing::Membership {
    sharing::Membership {
        verified: Some(people.iter().map(|person| (*person).to_owned()).collect()),
        listed,
    }
}

fn member(id: &str, handle: &str) -> crate::network::ProjectMember {
    crate::network::ProjectMember {
        user_id: id.to_owned(),
        handle: handle.to_owned(),
    }
}

struct Sharing {
    runtime: Runtime,
    _root: tempfile::TempDir,
    ana: String,
    ben: String,
    terminal: RemoteSession,
    events: broadcast::Receiver<Event>,
}

fn sharing_fixture() -> Sharing {
    let (mut runtime, root) = registry_fixture();
    sign_in(&mut runtime, false);
    let (ana, ben) = (Uuid::now_v7().to_string(), Uuid::now_v7().to_string());
    know_friends(
        &mut runtime,
        &[(&ana, "ana", "Ana Lima"), (&ben, "ben", "Ben Okafor")],
    );
    let terminal = RemoteSession {
        name: "Build".to_owned(),
        shared_with: vec![ana.clone()],
        ..my_terminal("laptop")
    };
    runtime.replace_remotes(vec![terminal.clone()]);
    let events = runtime.events.subscribe();
    Sharing {
        runtime,
        _root: root,
        ana,
        ben,
        terminal,
        events,
    }
}

#[tokio::test]
async fn sharing_requires_consent_for_every_new_recipient_even_when_the_count_shrinks() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        mut terminal,
        _root,
        ..
    } = sharing_fixture();
    let facts = sharing::Facts {
        friends: Some(signed(&[(&ana, "ana"), (&ben, "ben")])),
        ..Default::default()
    };
    let lists: [&[&str]; 5] = [&[], &[&ana], &[&ben], &[&ana, &ben], &[&ben, &ana]];
    for current in lists {
        terminal.shared_with = current.iter().map(|s| s.to_string()).collect();
        runtime.replace_remotes(vec![terminal.clone()]);
        for expected in lists {
            let seen = RemoteSession {
                shared_with: expected.iter().map(|s| s.to_string()).collect(),
                ..terminal.clone()
            };
            for requested in lists {
                let adds = requested
                    .iter()
                    .any(|id| !expected.contains(id) || !current.contains(id));
                let asked = question(&runtime, &facts, &share(&seen, requested)).is_some();
                assert_eq!(
                    asked, adds,
                    "current {current:?}, seen {expected:?}, request {requested:?}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_share_that_the_kodosi_command_widens_waits_for_the_app_then_goes_to_its_computer() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let widening = share(&terminal, &[&ana, &ben]);
    runtime.command(
        &as_client(&runtime, widening.clone()),
        command,
        command_life.clone(),
        Origin::Command,
    );
    assert_eq!(
        heard_by(&mut events),
        [],
        "the question waits for what it needs"
    );
    complete_next_job(&mut runtime).await;
    let asked = heard_by(&mut events);
    assert_eq!(asked.len(), 2, "{asked:?}");
    let (question, waiting) = (&asked[0], &asked[1]);
    assert_eq!(question.0, Some(app), "only the app hears the question");
    assert_eq!(
        question.1,
        json!({"type":"sharing.approval","approvalId":question.1["approvalId"],
            "operation":"session.share","title":"Share “Build” with @ben?",
            "message":"@ben gets full control: they can type anything as you on laptop.",
            "consent":"I trust @ben with my computer.","confirm":"Share",
            "asker":"The kodosi command asked for this.","readSeconds":5,
            "accountUserId":"owner","accountEpoch":0}),
        "a person whom this device cannot find in the signed friend list goes by the handle"
    );
    assert_eq!(waiting.0, Some(command));
    assert_eq!(
        (waiting.1["type"].as_str(), waiting.1["message"].as_str()),
        (
            Some("sharing.waiting"),
            Some("Waiting for your OK in the Kodosi app.")
        )
    );
    assert!(runtime.jobs.is_empty(), "nothing runs before the answer");

    let (later, later_life) = (Uuid::now_v7(), CancellationToken::new());
    runtime.join(later, &later_life, Origin::App, oneshot::channel().0);
    let shown = heard_by(&mut events);
    assert_eq!(
        (shown[0].0, &shown[0].1["approvalId"]),
        (Some(later), &question.1["approvalId"]),
        "an app that joins later shows the question too"
    );

    runtime.command(
        &as_client(&runtime, allow(&question.1, true)),
        command,
        command_life,
        Origin::Command,
    );
    let refused = heard_by(&mut events);
    assert_eq!(
        (refused[0].0, refused[0].1["message"].as_str()),
        (
            Some(command),
            Some("Only the Kodosi app can allow sharing.")
        )
    );
    assert!(runtime.jobs.is_empty());

    runtime.command(
        &as_client(&runtime, allow(&question.1, true)),
        app,
        app_life,
        Origin::App,
    );
    let mut answered = heard_by(&mut events)
        .into_iter()
        .map(|(to, event)| (to, event["type"].as_str().unwrap().to_owned()))
        .collect::<Vec<_>>();
    answered.sort();
    let mut expected = vec![
        (Some(app), "sharing.approvalEnded".to_owned()),
        (Some(later), "sharing.approvalEnded".to_owned()),
        (Some(app), "sharing.result".to_owned()),
    ];
    expected.sort();
    assert_eq!(answered, expected);
    assert_eq!(
        runtime
            .destination(&widening, None, Origin::Command)
            .unwrap()
            .as_deref(),
        Some("laptop")
    );
    let sent = timeout(Duration::from_secs(30), runtime.jobs.join_next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        matches!(&sent.completion, Completion::Asked { command, .. } if *command == widening),
        "the allowed share goes to the computer of the terminal as it was sent"
    );
}

#[tokio::test(start_paused = true)]
async fn a_question_that_the_app_refuses_that_waits_too_long_or_that_another_account_finds_ends() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let ask = async |runtime: &mut Runtime, events: &mut broadcast::Receiver<Event>| {
        runtime.command(
            &as_client(runtime, share(&terminal, &[&ana, &ben])),
            command,
            command_life.clone(),
            Origin::Command,
        );
        complete_next_job(runtime).await;
        heard_by(events).swap_remove(0).1
    };
    let ended = |events: &mut broadcast::Receiver<Event>| {
        let heard = heard_by(events);
        let outcome = heard
            .iter()
            .find(|(to, event)| *to == Some(app) && event["type"] == "sharing.approvalEnded")
            .map(|(_, event)| event["outcome"].clone());
        let error = heard
            .iter()
            .find(|(to, event)| *to == Some(command) && event["type"] == "session.error")
            .map(|(_, event)| (event["message"].clone(), event.get("refused").cloned()));
        (outcome, error)
    };

    let question = ask(&mut runtime, &mut events).await;
    runtime.command(
        &as_client(&runtime, allow(&question, false)),
        app,
        app_life.clone(),
        Origin::App,
    );
    assert_eq!(
        ended(&mut events),
        (
            Some(json!("refused")),
            Some((
                json!("You did not allow this in Kodosi."),
                Some(json!(true))
            ))
        ),
        "an app ends a request that the owner did not allow without an error"
    );

    ask(&mut runtime, &mut events).await;
    let almost = crate::protocol::APPROVAL_WAIT
        .checked_sub(Duration::from_secs(1))
        .unwrap();
    tokio::time::advance(almost).await;
    runtime.expire_approvals();
    assert_eq!(ended(&mut events), (None, None));
    tokio::time::advance(Duration::from_secs(1)).await;
    runtime.expire_approvals();
    assert_eq!(
        ended(&mut events),
        (
            Some(json!("expired")),
            Some((
                json!("Kodosi did not get your OK in time."),
                Some(json!(true))
            ))
        )
    );

    let late = ask(&mut runtime, &mut events).await;
    tokio::time::advance(crate::protocol::APPROVAL_WAIT).await;
    runtime.command(
        &as_client(&runtime, allow(&late, true)),
        app,
        app_life,
        Origin::App,
    );
    assert_eq!(ended(&mut events).0, Some(json!("expired")));
    assert!(runtime.jobs.is_empty());

    ask(&mut runtime, &mut events).await;
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "someone else".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "Other".to_owned(),
        enrolled: true,
    });
    runtime.synchronize_account().unwrap();
    assert_eq!(
        ended(&mut events),
        (
            Some(json!("expired")),
            Some((json!(Error::Stale.text().to_string()), None))
        ),
        "a question that another account ends was never the owner's to refuse"
    );
    assert!(runtime.approvals.is_empty() && runtime.jobs.is_empty());
}

#[tokio::test]
async fn with_no_app_a_widening_is_refused_and_narrowing_or_another_device_asks_nothing() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let mut sent = async |runtime: &mut Runtime, users: &[&str], origin: Origin| {
        runtime.command(
            &as_client(runtime, share(&terminal, users)),
            command,
            command_life.clone(),
            origin,
        );
        if origin == Origin::Command && users.len() > 1 {
            complete_next_job(runtime).await;
        }
        heard_by(&mut events)
            .into_iter()
            .map(|(to, event)| (to, event["type"].clone(), event["message"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sent(&mut runtime, &[&ana, &ben], Origin::Command).await,
        [(
            Some(command),
            json!("session.error"),
            json!(
                "Open Kodosi on this computer to approve, or start the action in Kodosi on another of your devices."
            )
        )]
    );
    assert!(runtime.approvals.is_empty() && runtime.jobs.is_empty());
    assert_eq!(
        sent(&mut runtime, &[&ana, &ben], Origin::Device).await,
        [(
            Some(command),
            json!("session.error"),
            json!("Only the computer that hosts this session can change it.")
        )],
        "a share from another device was asked there, and does not travel on"
    );
    assert!(runtime.jobs.is_empty());
    assert_eq!(
        sent(&mut runtime, &[], Origin::Command).await,
        Vec::<(Option<Uuid>, Value, Value)>::new()
    );
    assert_eq!(
        runtime.jobs.len(),
        1,
        "a narrowing share goes to the computer of the terminal at once"
    );
    runtime.jobs.shutdown().await;
}

#[tokio::test]
async fn only_the_owner_shares_a_terminal_of_another_computer_and_only_while_it_is_online() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let friends = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let away = RemoteSession {
        online: false,
        ..my_terminal("desk")
    };
    runtime.replace_remotes(vec![friends.clone(), away.clone()]);
    for (terminal, refusal) in [
        (&friends, "Only the owner can share this session."),
        (&away, "desk is offline. Share when it is back."),
    ] {
        let refused = runtime
            .destination(&share(terminal, &[]), None, Origin::App)
            .unwrap_err();
        assert_eq!(refused.to_string(), refusal);
    }
}

#[tokio::test]
async fn a_question_comes_only_after_the_checks_that_this_device_can_make() {
    let Sharing {
        mut runtime,
        mut events,
        ..
    } = sharing_fixture();
    let (_app, _app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let theirs = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![theirs.clone()]);
    runtime.cached_events.insert(
        "devices.hosts".to_owned(),
        json!({"type":"devices.hosts","deviceIds":["desk"]}),
    );
    let start = json!({"type":"session.create","requestId":Uuid::now_v7(),"name":"New",
        "projectId":Uuid::now_v7()});
    let mut away = as_client(&runtime, serde_json::from_value::<Command>(start).unwrap());
    away.computer = Some("laptop".to_owned());
    #[cfg(feature = "host")]
    let like_no_terminal = json!({"type":"session.create","requestId":Uuid::now_v7(),"name":"New",
        "projectId":Uuid::now_v7(),"like":Uuid::now_v7()});
    for (envelope, refusal) in [
        (
            as_client(&runtime, attach(&theirs, Uuid::now_v7())),
            "Only the owner can change this session.",
        ),
        (away, "That computer is not online."),
        #[cfg(feature = "host")]
        (
            as_client(
                &runtime,
                serde_json::from_value::<Command>(like_no_terminal).unwrap(),
            ),
            "This session is not available.",
        ),
    ] {
        runtime.command(&envelope, command, command_life.clone(), Origin::Command);
        let heard = heard_by(&mut events);
        assert_eq!(
            heard
                .iter()
                .map(|(_, event)| (event["type"].as_str(), event["message"].as_str()))
                .collect::<Vec<_>>(),
            [(Some("session.error"), Some(refusal))],
            "{heard:?}"
        );
        assert!(runtime.jobs.is_empty() && runtime.approvals.is_empty());
    }
}

#[tokio::test]
async fn the_owner_is_asked_only_when_someone_new_would_get_in() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let user = || Uuid::now_v7().to_string();
    let (ana, ben, carl, dan, erin, eve) = (user(), user(), user(), user(), user(), user());
    know_friends(
        &mut runtime,
        &[
            (&ana, "ana", "Ana Lima"),
            (&ben, "ben", "Ben Okafor"),
            (&dan, "dan", "Dan"),
            (&erin, "erin", "Erin Wu"),
            (&eve, "eve", "Your Bank"),
        ],
    );
    let friends = || signed(&[(&ana, "ana"), (&ben, "ben"), (&dan, "dan"), (&erin, "erin")]);
    let project = || Uuid::now_v7();
    let (release, solo, team) = (project(), project(), project());
    let (quiet, crowded, unchecked) = (project(), project(), project());
    runtime.cached_events.insert(
        "projects.snapshot".to_owned(),
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":release,"name":"Release","ownerUserId":"owner"},
            {"id":solo,"name":"Solo","ownerUserId":"owner"},
            {"id":team,"name":"Team","ownerUserId":"owner"},
            {"id":quiet,"name":"Quiet","ownerUserId":"owner"},
            {"id":crowded,"name":"Crowded","ownerUserId":"owner"},
            {"id":unchecked,"name":"Unchecked","ownerUserId":"owner"}]}),
    );
    let in_release = RemoteSession {
        name: "Deploy".to_owned(),
        project_id: Some(release),
        shared_with: vec![ana.clone()],
        ..my_terminal("laptop")
    };
    let with_ben = RemoteSession {
        name: "Docs".to_owned(),
        shared_with: vec![ben.clone()],
        ..my_terminal("laptop")
    };
    let in_solo = RemoteSession {
        name: "Notes".to_owned(),
        project_id: Some(solo),
        ..my_terminal("laptop")
    };
    let terminals = vec![in_release.clone(), with_ben.clone(), in_solo];
    runtime.replace_remotes(terminals.clone());
    let me = member("owner", "you");
    let facts_with = |release_people: sharing::Membership| sharing::Facts {
        friends: Some(friends()),
        terminals: Some(terminals.clone()),
        members: sharing::Members::from([
            (release, release_people),
            (solo, verified(&["owner"], vec![me.clone()])),
            (
                team,
                verified(&["owner", &ben], vec![me.clone(), member(&ben, "ben")]),
            ),
            (quiet, verified(&["owner", &ben], vec![me.clone()])),
            (
                crowded,
                verified(&["owner"], vec![me.clone(), member(&ben, "ben")]),
            ),
            (unchecked, sharing::Membership::default()),
        ]),
        device: None,
        account: None,
    };
    let listed_release = vec![me.clone(), member(&ana, "ana"), member(&carl, "carl")];
    let all = facts_with(verified(
        &["owner", &ana, &carl, &eve],
        listed_release.clone(),
    ));
    let carl_unlisted = facts_with(verified(
        &["owner", &ana, &carl],
        vec![me.clone(), member(&ana, "ana")],
    ));
    let only_friends = facts_with(verified(&["owner", &ana], listed_release.clone()));
    let unverified = facts_with(sharing::Membership::default());
    let carl_in_release = || verified(&["owner", &ana, &carl], listed_release.clone());
    let two_in_release = sharing::Facts {
        terminals: Some(vec![
            in_release.clone(),
            RemoteSession {
                project_id: Some(release),
                ..with_ben.clone()
            },
        ]),
        ..facts_with(carl_in_release())
    };
    let mut carl_in_two = facts_with(carl_in_release());
    carl_in_two.members.insert(
        solo,
        verified(&["owner", &carl], vec![me.clone(), member(&carl, "carl")]),
    );
    let mut resent = share(&with_ben, &[&ben]);
    if let Command::ShareSession {
        expected_user_ids, ..
    } = &mut resent
    {
        *expected_user_ids = None;
    }
    let create = |project: Uuid| {
        let start =
            json!({"type":"session.create","requestId":user(),"projectId":project,"name":"New"});
        serde_json::from_value::<Command>(start).unwrap()
    };
    let root = [0xab; 32];
    let invite = |handle: &str| crate::identity::friends::invite(handle, &root);
    let mut known_root = facts_with(verified(&["owner", &ana, &carl], listed_release));
    if let Some(friends) = &mut known_root.friends {
        friends.list.friends.get_mut(&ben).unwrap().root = Some(crate::hex::hex(&root));
    }
    let mut erin_verified = facts_with(verified(&["owner", &ana, &carl], Vec::new()));
    if let Some(friends) = &mut erin_verified.friends {
        friends.list.friends.get_mut(&erin).unwrap().verified = true;
    }
    let befriend_carl = "@carl is in Release with your session there. As your friend, they get full control of it. Be friends only with people you would let use your computer.";
    let befriend_anybody = "Friends you share a session or project with get full control of it. Be friends only with people you would let use your computer.";
    let identity = "The identity in the invite starts with abab abab abab abab.";
    let cases = [
        (&all, share(&with_ben, &[&ben]), None),
        (&all, share(&with_ben, &[]), None),
        (
            &all,
            share(&with_ben, &[&ben, &ana, &erin]),
            Some(asks([
                "Share “Docs” with Ana Lima (@ana) and Erin Wu (@erin)?",
                "Ana Lima (@ana) and Erin Wu (@erin) get full control: they can type anything as you on laptop.",
                "I trust Ana Lima (@ana) and Erin Wu (@erin) with my computer.",
                "Share",
            ])),
        ),
        (
            &all,
            resent,
            Some(asks([
                "Share “Docs” with Ben Okafor (@ben)?",
                "Ben Okafor (@ben) gets full control: they can type anything as you on laptop.",
                "I trust Ben Okafor (@ben) with my computer.",
                "Share",
            ])),
        ),
        (
            &all,
            share(&with_ben, &[&ben, &dan]),
            Some(asks([
                "Share “Docs” with @dan?",
                "@dan gets full control: they can type anything as you on laptop.",
                "I trust @dan with my computer.",
                "Share",
            ])),
        ),
        (&all, attach(&with_ben, solo), None),
        (&all, attach(&with_ben, team), None),
        (
            &all,
            attach(&in_release, team),
            Some(asks([
                "Share “Deploy” with Team?",
                "Ben Okafor (@ben) gets full control, and so will friends of yours who join later. It leaves Release.",
                "I trust Ben Okafor (@ben) with my computer.",
                "Share",
            ])),
        ),
        (
            &all,
            attach(&in_release, quiet),
            Some(asks([
                "Share “Deploy” with Quiet?",
                "Ben Okafor (@ben) gets full control, and so will friends of yours who join later. It leaves Release.",
                "I trust Ben Okafor (@ben) with my computer.",
                "Share",
            ])),
        ),
        (
            &all,
            attach(&in_release, unchecked),
            Some(asks([
                "Share “Deploy” with Unchecked?",
                "Members of Unchecked who are your friends get full control, and so will friends of yours who join later. It leaves Release.",
                "I trust the members of Unchecked with my computer.",
                "Share",
            ])),
        ),
        (&all, attach(&in_release, release), None),
        (&all, create(solo), None),
        (&all, create(crowded), None),
        (
            &all,
            create(team),
            Some(asks([
                "Start the new session in Team?",
                "Ben Okafor (@ben) gets full control of it, and so will friends of yours who join later.",
                "I trust Ben Okafor (@ben) with my computer.",
                "Start",
            ])),
        ),
        (
            &all,
            create(unchecked),
            Some(asks([
                "Start the new session in Unchecked?",
                "Members of Unchecked who are your friends get full control of it, and so will friends of yours who join later.",
                "I trust the members of Unchecked with my computer.",
                "Start",
            ])),
        ),
        (
            &all,
            Command::InviteProject {
                request_id: user(),
                project_id: release.to_string(),
                user_id: eve.clone(),
            },
            Some(asks([
                "Invite @eve to Release?",
                "@eve sees its chat and tasks and gets full control of your session in it.",
                "I trust @eve with my computer.",
                "Invite",
            ])),
        ),
        (
            &all,
            befriend("CARL", true),
            Some(asks([
                "Accept @carl as a friend?",
                befriend_carl,
                "I trust @carl with my computer.",
                "Accept",
            ])),
        ),
        (
            &all,
            befriend("eve", false),
            Some(asks([
                "Add @eve as a friend?",
                befriend_anybody,
                "I trust @eve with my computer.",
                "Add",
            ])),
        ),
        (
            &two_in_release,
            befriend("carl", false),
            Some(asks([
                "Add @carl as a friend?",
                "@carl is in Release with your sessions there. As your friend, they get full control of them. Be friends only with people you would let use your computer.",
                "I trust @carl with my computer.",
                "Add",
            ])),
        ),
        (
            &carl_in_two,
            befriend("carl", false),
            Some(asks([
                "Add @carl as a friend?",
                "@carl is in projects with 2 of your sessions. As your friend, they get full control of them. Be friends only with people you would let use your computer.",
                "I trust @carl with my computer.",
                "Add",
            ])),
        ),
        (
            &carl_unlisted,
            befriend("carl", false),
            Some(asks([
                "Add @carl as a friend?",
                befriend_anybody,
                "I trust @carl with my computer.",
                "Add",
            ])),
        ),
        (
            &only_friends,
            befriend("dora", false),
            Some(asks([
                "Add @dora as a friend?",
                befriend_anybody,
                "I trust @dora with my computer.",
                "Add",
            ])),
        ),
        (
            &all,
            befriend(&invite("dora"), false),
            Some(asks([
                "Add @dora as a friend?",
                &format!("{befriend_anybody} {identity}"),
                "I trust @dora with my computer.",
                "Add",
            ])),
        ),
        (
            &all,
            befriend("ana", false),
            Some(asks([
                "Add Ana Lima (@ana) as a friend?",
                befriend_anybody,
                "I trust Ana Lima (@ana) with my computer.",
                "Add",
            ])),
        ),
        (
            &all,
            trust("ben"),
            Some(asks([
                "Trust the new identity of Ben Okafor (@ben)?",
                "Whoever holds it gets full control of your sessions shared with Ben Okafor (@ben). Trust it only if they told you that their identity changed.",
                "Ben Okafor (@ben) told me that their identity changed.",
                "Trust",
            ])),
        ),
        (
            &all,
            trust("erin"),
            Some(asks([
                "Trust the new identity of Erin Wu (@erin)?",
                "Whoever holds it can act as Erin Wu (@erin), with full control of each session and project that you share with them. Trust it only if they told you that their identity changed.",
                "Erin Wu (@erin) told me that their identity changed.",
                "Trust",
            ])),
        ),
        (
            &unverified,
            trust("erin"),
            Some(asks([
                "Trust the new identity of Erin Wu (@erin)?",
                "Whoever holds it gets full control of your sessions shared with Erin Wu (@erin). Trust it only if they told you that their identity changed.",
                "Erin Wu (@erin) told me that their identity changed.",
                "Trust",
            ])),
        ),
        (&erin_verified, trust("erin"), None),
        (
            &all,
            verify("ben", invite("ben")),
            Some(asks([
                "Trust the new identity of Ben Okafor (@ben)?",
                &format!(
                    "Whoever holds it gets full control of your sessions shared with Ben Okafor (@ben). {identity}"
                ),
                "This invite came from Ben Okafor (@ben).",
                "Trust",
            ])),
        ),
        (
            &known_root,
            verify("ben", invite("ben")),
            Some(asks([
                "Verify Ben Okafor (@ben)?",
                &format!(
                    "Whoever holds it gets full control of your sessions shared with Ben Okafor (@ben). {identity}"
                ),
                "This invite came from Ben Okafor (@ben).",
                "Verify",
            ])),
        ),
        (
            &all,
            verify("erin", invite("erin")),
            Some(asks([
                "Trust the new identity of Erin Wu (@erin)?",
                &format!(
                    "Whoever holds it can act as Erin Wu (@erin), with full control of each session and project that you share with them. {identity}"
                ),
                "This invite came from Erin Wu (@erin).",
                "Trust",
            ])),
        ),
        (
            &all,
            verify("carl", invite("carl")),
            Some(asks([
                "Add @carl as a friend?",
                &format!("{befriend_carl} {identity}"),
                "I trust @carl with my computer.",
                "Add",
            ])),
        ),
        (&all, verify("carl", invite("ana")), None),
    ];
    for (facts, command, expected) in cases {
        assert_eq!(question(&runtime, facts, &command), expected, "{command:?}");
    }
}

#[tokio::test]
async fn a_device_joins_the_account_only_with_the_owners_ok_in_the_app() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let approve = Command::ApproveDevice {
        code: "abcd efgh jkmn".to_owned(),
        request_id: Uuid::now_v7().to_string(),
    };
    let shows = sharing::Facts {
        device: Some(Ok("Phone of Mallory".to_owned())),
        ..sharing::Facts::default()
    };
    assert_eq!(
        question(&runtime, &shows, &approve),
        Some(asks([
            "Add the device “Phone of Mallory” to your account?",
            "It gets full control of your sessions. Approve it only if it is yours and shows the code ABCD-EFGH-JKMN.",
            "“Phone of Mallory” is my device.",
            "Approve",
        ]))
    );
    let unknown = sharing::Facts {
        device: Some(Err(crate::text::Text::plain("No device has this code."))),
        ..sharing::Facts::default()
    };
    assert_eq!(
        runtime
            .gate(&approve, Origin::Command, &unknown)
            .err()
            .map(|error| error.to_string()),
        Some("No device has this code.".to_owned()),
        "a code that approves nothing asks nothing"
    );
    let none = sharing::Facts::default();
    assert!(
        runtime.gate(&approve, Origin::Command, &none).is_err(),
        "an approval never runs without the question, also when its device was not read"
    );
    let mut events = runtime.events.subscribe();
    let (agent, agent_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, approve.clone()),
        agent,
        agent_life,
        Origin::Command,
    );
    assert_eq!(
        (runtime.jobs.len(), heard_by(&mut events).len()),
        (1, 0),
        "the runtime starts one job and tells nobody yet"
    );
    assert!(
        matches!(
            runtime.jobs.join_next().await.unwrap().unwrap().completion,
            Completion::Checked { .. }
        ),
        "the job reads the device of the code for the question, and approves nothing"
    );
    let offer = Command::OfferDevice {
        request_id: Uuid::now_v7().to_string(),
    };
    let key = Command::CreateRecoveryKey {
        request_id: Uuid::now_v7().to_string(),
    };
    assert_eq!(
        question(&runtime, &none, &offer),
        Some(asks([
            "Show a code that adds a device to your account?",
            "A device that uses the code joins your account and gets full control of your sessions.",
            "I asked for this code to add a device of mine.",
            "Show code",
        ]))
    );
    assert_eq!(
        question(&runtime, &none, &key).map(|[title, ..]| title),
        Some("Make a new recovery key?".to_owned())
    );
    for command in [&approve, &offer, &key] {
        assert!(
            matches!(
                runtime.gate(command, Origin::App, &shows),
                Ok(sharing::Gate::Open)
            ),
            "the app's own screen is the owner's OK"
        );
    }
}

#[tokio::test]
async fn a_friend_request_by_name_goes_to_a_project_member_only_if_this_device_verified_them() {
    let (runtime, _root) = registry_fixture();
    let named = || sharing::Named {
        handle: "ana".to_owned(),
        listed: None,
    };
    let listed = || vec![member("mallory", "ana"), member("ana", "ana")];
    let account = |members: sharing::Members| {
        let network = runtime.network.clone();
        async move {
            sharing::account_of(&network, named(), None, &members)
                .await
                .ok()
        }
    };
    let project = Uuid::now_v7();
    assert_eq!(
        account(sharing::Members::from([(
            project,
            verified(&["ana"], listed())
        )]))
        .await,
        Some("ana".to_owned()),
        "a member that the server lists with the same name, and that this device did not verify, is not the one"
    );
    assert_eq!(
        account(sharing::Members::from([(
            project,
            verified(&["ben"], listed())
        )]))
        .await,
        None,
        "with no verified member of that name the server decides, and here it does not answer"
    );
}

#[tokio::test]
async fn the_owner_is_asked_while_this_device_cannot_tell_who_would_get_in() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        ..
    } = sharing_fixture();
    let (team, solo) = (Uuid::now_v7(), Uuid::now_v7());
    runtime.cached_events.insert(
        "projects.snapshot".to_owned(),
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":team,"name":"Team","ownerUserId":"owner"},
            {"id":solo,"name":"Solo","ownerUserId":"owner"}]}),
    );
    let friends = || Some(signed(&[(&ana, "ana"), (&ben, "ben")]));
    let in_solo = RemoteSession {
        shared_with: Vec::new(),
        project_id: Some(solo),
        ..terminal.clone()
    };
    let facts = |terminals: Option<Vec<RemoteSession>>| sharing::Facts {
        friends: friends(),
        terminals,
        members: sharing::Members::from([
            (team, verified(&["owner", &ben], Vec::new())),
            (solo, verified(&["owner"], Vec::new())),
        ]),
        device: None,
        account: None,
    };
    let fresh = facts(Some(vec![terminal.clone()]));
    let generic = "Members of Team who are your friends get full control, and so will friends of yours who join later.";
    let message = |runtime: &Runtime, facts: &sharing::Facts, command: &Command| {
        question(runtime, facts, command).map(|[_, message, ..]| message)
    };
    assert_eq!(
        message(&runtime, &fresh, &attach(&terminal, team)),
        Some(
            "Ben Okafor (@ben) gets full control, and so will friends of yours who join later."
                .to_owned()
        )
    );

    know_friends(&mut runtime, &[(&ana, "ana", "Ana Lima")]);
    assert_eq!(
        message(&runtime, &fresh, &attach(&terminal, team)),
        Some("@ben gets full control, and so will friends of yours who join later.".to_owned()),
        "a friend of the signed list whom the server leaves out still gets in"
    );
    let friends_unknown = sharing::Facts {
        friends: None,
        ..facts(Some(vec![terminal.clone()]))
    };
    assert_eq!(
        message(&runtime, &friends_unknown, &attach(&terminal, team)).as_deref(),
        Some(generic),
        "a device that could not read the signed friend list asks"
    );
    know_friends(
        &mut runtime,
        &[(&ana, "ana", "Ana Lima"), (&ben, "ben", "Ben Okafor")],
    );

    let stale = RemoteSession {
        project_id: Some(team),
        ..in_solo.clone()
    };
    runtime.replace_remotes(vec![stale.clone()]);
    assert_eq!(
        message(&runtime, &facts(Some(vec![in_solo.clone()])), &attach(&stale, team)),
        Some(
            "Ben Okafor (@ben) gets full control, and so will friends of yours who join later. It leaves Solo."
                .to_owned()
        ),
        "the server's list of now decides where the terminal is, not the list that this device keeps"
    );
    assert_eq!(
        message(&runtime, &facts(None), &attach(&stale, team)),
        Some(
            "Ben Okafor (@ben) gets full control, and so will friends of yours who join later."
                .to_owned()
        ),
        "a device that could not read where the terminal is asks"
    );
    assert_eq!(
        message(&runtime, &facts(None), &attach(&stale, solo)).as_deref(),
        Some(
            "Members of Solo who are your friends get full control, and so will friends of yours who join later."
        ),
        "it asks also when nobody seems to gain the terminal"
    );
    let invite = |project: Uuid| Command::InviteProject {
        request_id: Uuid::now_v7().to_string(),
        project_id: project.to_string(),
        user_id: ben.clone(),
    };
    assert_eq!(
        [team, solo].map(|project| message(&runtime, &facts(None), &invite(project)).unwrap()),
        [
            "Ben Okafor (@ben) sees its chat and tasks and gets full control of your session in it.",
            "Ben Okafor (@ben) sees its chat and tasks and gets full control of your sessions in it.",
        ],
        "an invite counts the sessions that this device lists in the project"
    );

    runtime.replace_remotes(vec![in_solo.clone()]);
    let in_solo_only = facts(Some(vec![in_solo]));
    assert_eq!(
        message(&runtime, &in_solo_only, &trust("ben")),
        Some(
            "Whoever holds it can act as Ben Okafor (@ben), with full control of each session and project that you share with them. Trust it only if they told you that their identity changed."
                .to_owned()
        )
    );
    assert_eq!(
        message(&runtime, &facts(None), &trust("ben")),
        Some(
            "Whoever holds it gets full control of your sessions shared with Ben Okafor (@ben). Trust it only if they told you that their identity changed."
                .to_owned()
        ),
        "a device that could not read the sessions of the account counts the friend in"
    );

    runtime.scope.user = None;
    assert!(matches!(
        runtime.gate(&attach(&terminal, team), Origin::Command, &fresh),
        Err(Error::Refused(text)) if text.to_string() == "Sign in to continue."
    ));
}

#[tokio::test]
async fn requests_that_change_who_has_access_decide_one_after_another() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, _app_life) = joined(&mut runtime, Origin::App);
    let (first, first_life) = joined(&mut runtime, Origin::Command);
    let (second, second_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        first,
        first_life.clone(),
        Origin::Command,
    );
    let accept = befriend("eve", true);
    runtime.command(
        &as_client(&runtime, accept.clone()),
        second,
        second_life,
        Origin::Command,
    );
    let waits = heard_by(&mut events);
    assert_eq!(
        waits
            .iter()
            .map(|(to, event)| (*to, event["type"].as_str(), event["message"].as_str()))
            .collect::<Vec<_>>(),
        [(
            Some(second),
            Some("sharing.waiting"),
            Some("Waiting for an earlier request to end.")
        )]
    );
    assert_eq!(runtime.jobs.len(), 1, "only the first request reads");
    complete_next_job(&mut runtime).await;
    let asked = heard_by(&mut events);
    assert_eq!(asked[0].1["operation"], "session.share");
    assert!(runtime.jobs.is_empty(), "the second request still waits");

    first_life.cancel();
    runtime.expire_approvals();
    runtime.advance_lane();
    assert_eq!(
        runtime.jobs.len(),
        1,
        "the second request reads only after the first one ended"
    );
    complete_next_job(&mut runtime).await;
    let asked = heard_by(&mut events);
    let question = asked
        .iter()
        .find(|(to, event)| *to == Some(app) && event["type"] == "sharing.approval")
        .unwrap();
    assert_eq!(question.1["operation"], "friends.request.accept");
}

#[tokio::test]
async fn a_request_of_an_account_that_left_while_this_device_read_for_its_question_asks_nothing() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (_app, _app_life) = joined(&mut runtime, Origin::App);
    let (agent, agent_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        agent,
        agent_life,
        Origin::Command,
    );
    complete_next_job_for_an_account_that_left(&mut runtime).await;
    assert_eq!(
        heard_by(&mut events)
            .iter()
            .map(|(to, event)| (*to, event["type"].as_str()))
            .collect::<Vec<_>>(),
        [(Some(agent), Some("session.error"))]
    );
    assert!(runtime.approvals.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_request_whose_wait_runs_out_ends_while_the_question_before_it_stays_open() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (_app, _app_life) = joined(&mut runtime, Origin::App);
    let (first, first_life) = joined(&mut runtime, Origin::Command);
    let (second, second_life) = joined(&mut runtime, Origin::Command);
    let sent = Instant::now();
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        first,
        first_life,
        Origin::Command,
    );
    runtime.command(
        &as_client(&runtime, befriend("eve", true)),
        second,
        second_life.clone(),
        Origin::Command,
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    complete_next_job(&mut runtime).await;
    heard_by(&mut events);
    runtime.advance_lane();
    assert_eq!(
        heard_by(&mut events),
        [],
        "a request that still waits hears nothing"
    );
    assert_eq!(
        runtime.approvals_due(),
        Some(sent + crate::protocol::APPROVAL_WAIT),
        "the runtime wakes when the wait of the second request runs out"
    );
    let rest = crate::protocol::APPROVAL_WAIT
        .checked_sub(Duration::from_secs(1))
        .unwrap();
    tokio::time::advance(rest).await;
    runtime.expire_approvals();
    runtime.advance_lane();
    assert_eq!(
        heard_by(&mut events)
            .iter()
            .map(|(to, event)| (*to, event["type"].as_str(), event["message"].as_str()))
            .collect::<Vec<_>>(),
        [(
            Some(second),
            Some("friends.error"),
            Some("Other requests wait for your OK in the Kodosi app. Answer them first.")
        )]
    );
    assert!(
        runtime.approvals_due() > Some(Instant::now()),
        "no deadline that passed stays due, so the runtime does not wake for it again and again"
    );

    runtime.command(
        &as_client(&runtime, befriend("zoe", true)),
        second,
        second_life,
        Origin::Command,
    );
    assert_eq!(
        heard_by(&mut events)
            .iter()
            .map(|(to, event)| (*to, event["message"].as_str()))
            .collect::<Vec<_>>(),
        [(Some(second), Some("Waiting for an earlier request to end."))],
        "the question that stays open holds the queue for as long as it can be answered"
    );
}

#[tokio::test(start_paused = true)]
async fn a_request_that_the_owner_allowed_holds_the_queue_until_its_answer_or_its_time_ends() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (first, first_life) = joined(&mut runtime, Origin::Command);
    let (second, second_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        first,
        first_life,
        Origin::Command,
    );
    runtime.command(
        &as_client(&runtime, befriend("eve", true)),
        second,
        second_life,
        Origin::Command,
    );
    complete_next_job(&mut runtime).await;
    let question = heard_by(&mut events)
        .into_iter()
        .find(|(_, event)| event["type"] == "sharing.approval")
        .unwrap()
        .1;
    runtime.command(
        &as_client(&runtime, allow(&question, true)),
        app,
        app_life,
        Origin::App,
    );
    runtime.advance_lane();
    assert_eq!(
        runtime.jobs.len(),
        1,
        "the second request waits while the computer of the terminal makes the share"
    );

    tokio::time::advance(crate::protocol::answer_time("session.share")).await;
    runtime.advance_lane();
    assert_eq!(
        runtime.jobs.len(),
        2,
        "a share that got no answer in its time lets the second request read for its question"
    );
}

#[tokio::test]
async fn a_project_choice_asks_when_its_people_cannot_be_verified_and_counts_only_signed_friends() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let team = Uuid::now_v7();
    runtime.cached_events.insert(
        "projects.snapshot".to_owned(),
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":team,"name":"Team","ownerUserId":"owner"}]}),
    );
    runtime.command(
        &as_client(&runtime, attach(&terminal, team)),
        command,
        command_life.clone(),
        Origin::Command,
    );
    assert_eq!(heard_by(&mut events), []);
    complete_next_job(&mut runtime).await;
    let unverified = heard_by(&mut events);
    assert_eq!(
        (unverified[0].0, &unverified[0].1["message"]),
        (
            Some(app),
            &json!(
                "Members of Team who are your friends get full control, and so will friends of yours who join later."
            )
        ),
        "a project whose people this device cannot verify asks"
    );
    assert_eq!(unverified[1].1["type"], "sharing.waiting");

    runtime.command(
        &as_client(&runtime, allow(&unverified[0].1, false)),
        app,
        app_life,
        Origin::App,
    );
    let hidden = attach(&terminal, team);
    runtime.command(
        &as_client(&runtime, hidden.clone()),
        command,
        command_life.clone(),
        Origin::Command,
    );
    runtime.jobs.shutdown().await;
    heard_by(&mut events);
    let requester = sharing::Requester {
        consumer: command,
        lifetime: command_life,
        origin: Origin::Command,
    };
    let eve = Uuid::now_v7().to_string();
    know_friends(
        &mut runtime,
        &[
            (&ana, "ana", "Ana Lima"),
            (&ben, "ben", "Ben Okafor"),
            (&eve, "eve", "Eve Adams"),
        ],
    );
    let facts = |people: &[&str]| sharing::Facts {
        friends: Some(signed(&[(&ana, "ana"), (&ben, "ben")])),
        terminals: Some(vec![terminal.clone()]),
        members: sharing::Members::from([(team, verified(people, vec![member("owner", "you")]))]),
        device: None,
        account: None,
    };
    runtime.complete(Job {
        scope: runtime.scope.clone(),
        completion: Completion::Checked {
            held: Box::new(sharing::Held::new(&hidden, None, requester)),
            facts: facts(&["owner", &ben, &eve]),
        },
    });
    let asked = heard_by(&mut events);
    assert_eq!(
        (asked[0].0, &asked[0].1["operation"], &asked[0].1["message"]),
        (
            Some(app),
            &json!("session.attachProject"),
            &json!(
                "Ben Okafor (@ben) gets full control, and so will friends of yours who join later."
            )
        ),
        "a signed friend whom the server leaves out of the project asks, and a friend whom only the server lists is not named"
    );
    assert_eq!(asked[1].1["type"], "sharing.waiting");
    assert_eq!(
        question(&runtime, &facts(&["owner", &eve]), &attach(&terminal, team)),
        None,
        "a friend whom only the server lists gets no terminal, so nobody is asked"
    );
}

async fn friend_server(carl: &str, asked: bool) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (kept, carl) = (Arc::clone(&requests), carl.to_owned());
    let address = crate::network::fake_backend::serve(move |request| {
        if let Some(answer) = crate::network::fake_backend::admits(&request.line) {
            return answer;
        }
        let person = json!({"userId":carl,"handle":"carl","displayName":"Carl",
            "createdAt":"2026-12-01T09:00:00Z"});
        match request.line.as_str() {
            "GET /api/sessions" | "GET /api/friends" | "GET /api/friends/blocked" => {
                (200, json!([]))
            }
            project
                if project
                    .strip_prefix("GET /api/projects/")
                    .is_some_and(|id| !id.contains('/')) =>
            {
                (200, json!({"members":[{"userId":carl,"handle":"carl"}]}))
            }
            "GET /api/friends/requests" => (
                200,
                json!({"incoming":if asked { vec![person] } else { vec![] },"outgoing":[]}),
            ),
            "PUT /api/me/friend-list" => (204, Value::Null),
            "POST /api/friends/requests" => {
                let asked: Value = serde_json::from_slice(&request.body).unwrap();
                kept.lock().unwrap().push(asked.clone());
                match (asked["check"].as_bool(), asked["username"].as_str()) {
                    (Some(true), Some("carl")) => (200, person),
                    (Some(true), _) => (
                        404,
                        json!({"error":"No Kodosi account has this user name."}),
                    ),
                    _ => (204, Value::Null),
                }
            }
            "POST /api/friends/requests/carl/accept" => {
                kept.lock().unwrap().push(json!({"accept":"carl"}));
                (204, Value::Null)
            }
            _ => (404, json!({})),
        }
    })
    .await;
    (address, requests)
}

fn reaching(runtime: &mut Runtime, address: &str, storage: &tempfile::TempDir) {
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.to_owned(),
        client_id: "kodosi-app".into(),
        scopes: Vec::new(),
        data_root: storage.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled: true,
    });
    runtime.scope.network_generation = network.generation();
    runtime.network = network;
}

#[tokio::test]
async fn a_friend_request_asks_the_owner_only_about_a_user_name_that_can_get_it() {
    let Sharing {
        mut runtime,
        mut events,
        ..
    } = sharing_fixture();
    let carl = Uuid::now_v7().to_string();
    let (address, sent) = friend_server(&carl, false).await;
    let storage = tempfile::tempdir().unwrap();
    reaching(&mut runtime, &address, &storage);
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let ask =
        async |runtime: &mut Runtime, events: &mut broadcast::Receiver<Event>, username: &str| {
            runtime.command(
                &as_client(runtime, befriend(username, false)),
                command,
                command_life.clone(),
                Origin::Command,
            );
            complete_next_job(runtime).await;
            heard_by(events)
        };

    let unknown = ask(&mut runtime, &mut events, "leo").await;
    assert_eq!(
        unknown
            .iter()
            .map(|(to, event)| (
                *to,
                event["type"].as_str(),
                event["message"].as_str(),
                event.get("refused")
            ))
            .collect::<Vec<_>>(),
        [(
            Some(command),
            Some("friends.error"),
            Some("No Kodosi account has this user name."),
            None
        )],
        "a user name that cannot get a friend request ends the request at once, without a question"
    );

    let stranger = ask(&mut runtime, &mut events, "carl").await;
    let question = stranger
        .iter()
        .find(|(to, event)| *to == Some(app) && event["type"] == "sharing.approval")
        .map(|(_, question)| question.clone())
        .unwrap();
    assert_eq!(question["title"], "Add @carl as a friend?");
    runtime.command(
        &as_client(&runtime, allow(&question, true)),
        app,
        app_life,
        Origin::App,
    );
    complete_next_job(&mut runtime).await;
    heard_by(&mut events);
    assert_eq!(
        *sent.lock().unwrap(),
        [
            json!({"username":"leo","check":true}),
            json!({"username":"carl","check":true}),
            json!({"userId":carl}),
        ],
        "the request that the owner allowed goes to the account of its check, so the server counts the user name once"
    );

    let known = ask(&mut runtime, &mut events, "carl").await;
    assert!(
        known
            .iter()
            .any(|(to, event)| *to == Some(app) && event["type"] == "sharing.approval"),
        "{known:?}"
    );
    assert_eq!(
        sent.lock().unwrap().len(),
        3,
        "a person whom this device knows by the user name needs no check"
    );
    let mine = sharing::Facts {
        account: Some(Ok("owner".to_owned())),
        ..sharing::Facts::default()
    };
    assert_eq!(
        runtime
            .gate(&befriend("you", false), Origin::Command, &mine)
            .err()
            .map(|error| error.to_string()),
        Some("Choose another person.".to_owned()),
        "the owner's own user name, which a project of the owner lists, asks nothing"
    );
}

async fn befriend_carl(
    carl: &str,
    username: &str,
    asked: bool,
    allowed: bool,
) -> (
    Value,
    Value,
    Vec<Value>,
    crate::identity::friends::FriendList,
) {
    let Sharing {
        mut runtime,
        mut events,
        ..
    } = sharing_fixture();
    let incoming = if asked {
        vec![json!({"userId":carl,"handle":"carl","displayName":"Carl",
            "createdAt":"2026-12-01T09:00:00Z"})]
    } else {
        Vec::new()
    };
    runtime.cached_events.insert(
        "friends.snapshot".to_owned(),
        json!({"type":"friends.snapshot","friends":[],"incoming":incoming,"outgoing":[],
            "blocked":[]}),
    );
    let (address, sent) = friend_server(carl, asked).await;
    let storage = tempfile::tempdir().unwrap();
    reaching(&mut runtime, &address, &storage);
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, befriend(username, false)),
        command,
        command_life,
        Origin::Command,
    );
    complete_next_job(&mut runtime).await;
    let question = heard_by(&mut events)
        .into_iter()
        .find(|(to, event)| *to == Some(app) && event["type"] == "sharing.approval")
        .map(|(_, question)| question)
        .unwrap();
    runtime.command(
        &as_client(&runtime, allow(&question, allowed)),
        app,
        app_life,
        Origin::App,
    );
    if allowed {
        complete_next_job(&mut runtime).await;
    }
    let answer = heard_by(&mut events)
        .into_iter()
        .find(|(to, event)| {
            *to == Some(command)
                && crate::protocol::is_final(event["type"].as_str().unwrap_or_default())
        })
        .map(|(_, answer)| answer)
        .unwrap();
    let changes = sent
        .lock()
        .unwrap()
        .iter()
        .filter(|body| body["check"] != true)
        .cloned()
        .collect();
    let (friends, _) = runtime.network.signed_friends().await.unwrap();
    (question, answer, changes, friends)
}

#[tokio::test]
async fn befriending_accepts_the_request_of_a_person_who_asked_and_else_asks_them() {
    let carl = Uuid::now_v7().to_string();

    let (question, answer, changes, _) = befriend_carl(&carl, "carl", true, true).await;
    assert_eq!(question["title"], "Accept @carl as a friend?");
    assert_eq!(
        (&answer["type"], &answer["befriended"]),
        (&json!("friends.result"), &json!("accepted"))
    );
    assert_eq!(
        changes,
        [json!({"accept":"carl"})],
        "a person who asked gets no request of their own"
    );

    let (question, answer, changes, _) = befriend_carl(&carl, "carl", false, true).await;
    assert_eq!(question["title"], "Add @carl as a friend?");
    assert_eq!(
        (&answer["type"], &answer["befriended"]),
        (&json!("friends.result"), &json!("requested"))
    );
    assert_eq!(changes, [json!({"userId":carl})]);

    let (_, answer, changes, _) = befriend_carl(&carl, "carl", true, false).await;
    assert_eq!(
        (&answer["type"], &answer["refused"]),
        (&json!("friends.error"), &json!(true)),
        "an app ends quietly when the owner said no"
    );
    assert_eq!(changes, Vec::<Value>::new(), "a refusal sends nothing");
}

#[tokio::test]
async fn an_invite_accepts_the_request_of_a_person_who_asked_or_sends_one_and_verifies_them() {
    let carl = Uuid::now_v7().to_string();
    let root = "ab".repeat(32);
    let invite = format!("kodosi:carl:{root}");

    let (question, answer, changes, friends) = befriend_carl(&carl, &invite, true, true).await;
    assert_eq!(question["title"], "Accept @carl as a friend?");
    assert!(
        question["message"]
            .as_str()
            .unwrap()
            .ends_with("The identity in the invite starts with abab abab abab abab."),
        "{question}"
    );
    assert_eq!(answer["befriended"], "accepted");
    assert_eq!(changes, [json!({"accept":"carl"})]);
    let friend = &friends.friends[&carl];
    assert_eq!(
        (friend.root.as_deref(), friend.verified),
        (Some(root.as_str()), true)
    );

    let (_, answer, changes, friends) = befriend_carl(&carl, &invite, false, true).await;
    assert_eq!(answer["befriended"], "requested");
    assert_eq!(changes, [json!({"userId":carl})]);
    let friend = &friends.friends[&carl];
    assert_eq!(
        (friend.root.as_deref(), friend.verified),
        (Some(root.as_str()), true),
        "an invite verifies a person who did not ask as well"
    );
}

#[tokio::test]
async fn a_request_reads_what_its_question_counts_before_it_asks() {
    let team = Uuid::now_v7();
    let read = async |command: fn(&RemoteSession, Uuid) -> Command| {
        let Sharing {
            mut runtime,
            terminal,
            ..
        } = sharing_fixture();
        runtime.cached_events.insert(
            "projects.snapshot".to_owned(),
            json!({"type":"projects.snapshot","invitations":[],"projects":[
                {"id":team,"name":"Team","ownerUserId":"owner"}]}),
        );
        let (address, _sent) = friend_server("carl", false).await;
        let storage = tempfile::tempdir().unwrap();
        reaching(&mut runtime, &address, &storage);
        let (consumer, life) = joined(&mut runtime, Origin::Command);
        runtime.command(
            &as_client(&runtime, command(&terminal, team)),
            consumer,
            life,
            Origin::Command,
        );
        match runtime.jobs.join_next().await.unwrap().unwrap().completion {
            Completion::Checked { facts, .. } => facts,
            _ => panic!("the request did not read for its question"),
        }
    };
    assert!(
        read(attach).await.terminals.is_some(),
        "where a terminal of another computer is now comes from the server"
    );
    let invited = read(|_, project| Command::InviteProject {
        request_id: Uuid::now_v7().to_string(),
        project_id: project.to_string(),
        user_id: "ben".to_owned(),
    });
    assert!(
        invited.await.terminals.is_some(),
        "an invite counts the sessions of the project as the server lists them now"
    );
    let started = read(|_, project| {
        let start = json!({"type":"session.create","requestId":Uuid::now_v7(),"name":"New",
            "projectId":project});
        serde_json::from_value(start).unwrap()
    });
    assert_eq!(
        started.await.members.keys().collect::<Vec<_>>(),
        [&team],
        "a terminal that starts in a project reads who is in the project"
    );
}

#[tokio::test]
async fn reading_the_state_again_gives_an_app_its_open_questions_after_the_ready_event() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        ..
    } = sharing_fixture();
    let (app, _app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        command,
        command_life,
        Origin::Command,
    );
    complete_next_job(&mut runtime).await;
    let mut observed = |consumer: Uuid| {
        let (reply, mut answer) = oneshot::channel();
        runtime.request(Request::Observe { consumer, reply });
        let (events, _) = answer.try_recv().unwrap().unwrap();
        events
            .into_iter()
            .map(|event| (event.recipient, event.event.kind().to_owned()))
            .collect::<Vec<_>>()
    };
    let again = observed(app);
    assert_eq!(again[0].1, "system.ready");
    assert_eq!(
        again.last(),
        Some(&(Some(app), "sharing.approval".to_owned())),
        "an app that clears its questions on the ready event gets them again after it"
    );
    assert!(
        !observed(command)
            .iter()
            .any(|(_, kind)| kind == "sharing.approval"),
        "only an app answers questions"
    );
}

#[cfg(all(unix, feature = "host"))]
async fn running_here(runtime: &mut Runtime) -> Uuid {
    runtime.config.initial_shell = Some(SHELL.to_owned());
    let start = Command::CreateSession {
        request_id: Uuid::now_v7().to_string(),
        name: "Here".to_owned(),
        working_dir: None,
        project_id: None,
        resume: None,
        branch: None,
        worktrees: None,
        command: None,
        agent: None,
        prompt: None,
        like: None,
        size: None,
    };
    runtime
        .expect_answer(&start, Uuid::now_v7(), CancellationToken::new())
        .unwrap();
    runtime.apply(&start).unwrap();
    timeout(Duration::from_secs(20), async {
        while runtime.local.is_empty() {
            complete_next_job(runtime).await;
        }
    })
    .await
    .unwrap();
    *runtime.local.keys().next().unwrap()
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_share_of_a_terminal_here_asks_only_once_it_can_run() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let ben = Uuid::now_v7().to_string();
    know_friends(&mut runtime, &[(&ben, "ben", "Ben Okafor")]);
    let id = running_here(&mut runtime).await;
    let incarnation = runtime.local[&id].terminal.incarnation_id;
    let (_app, _app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let mut events = runtime.events.subscribe();
    for (expected, refusal) in [
        (
            vec![ben.clone()],
            "The sharing of this session changed. Open sharing again before you save.",
        ),
        (
            Vec::new(),
            "Remote access is still connecting. Try again when this device is online and approved.",
        ),
    ] {
        let widening = Command::ShareSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: id.to_string(),
            expected_runtime_incarnation_id: incarnation.to_string(),
            user_ids: vec![ben.clone()],
            expected_user_ids: Some(expected),
        };
        runtime.command(
            &as_client(&runtime, widening),
            command,
            command_life.clone(),
            Origin::Command,
        );
        assert_eq!(
            heard_by(&mut events)
                .iter()
                .map(|(_, event)| (event["type"].as_str(), event["message"].as_str()))
                .collect::<Vec<_>>(),
            [(Some("session.error"), Some(refusal))]
        );
        assert!(runtime.approvals.is_empty());
    }
    let terminal = runtime.local.remove(&id).unwrap().terminal;
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_counts_the_project_of_a_terminal_here_as_this_computer_keeps_it() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let id = running_here(&mut runtime).await;
    let team = Uuid::now_v7();
    runtime.local.get_mut(&id).unwrap().entry.project_id = Some(team.to_string());
    let again = Command::AttachSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: id.to_string(),
        expected_runtime_incarnation_id: runtime.local[&id].terminal.incarnation_id.to_string(),
        project_id: Some(team.to_string()),
    };
    assert_eq!(
        question(&runtime, &sharing::Facts::default(), &again),
        None,
        "the project that has the terminal already asks nothing, also with nothing read"
    );

    let (address, _sent) = friend_server("carl", false).await;
    let storage = tempfile::tempdir().unwrap();
    reaching(&mut runtime, &address, &storage);
    let (consumer, life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, befriend("carl", false)),
        consumer,
        life,
        Origin::Command,
    );
    let facts = loop {
        let job = runtime.jobs.join_next().await.unwrap().unwrap();
        if let Completion::Checked { facts, .. } = job.completion {
            break facts;
        }
    };
    assert_eq!(
        facts.members.get(&team).map(|people| {
            people
                .listed
                .iter()
                .map(|member| member.handle.as_str())
                .collect::<Vec<_>>()
        }),
        Some(vec!["carl"]),
        "a friend request reads who is in the project of a terminal here, to say if the person gets it"
    );
    let terminal = runtime.local.remove(&id).unwrap().terminal;
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_of_the_kodosi_command_asks_before_another_account_takes_the_terminals_here() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let id = running_here(&mut runtime).await;
    runtime.terminals_owner = Some("owner".to_owned());
    let mut events = runtime.events.subscribe();
    let signing = |user: &str| {
        let (reply, answer) = oneshot::channel();
        let sign_in = crate::network::SignIn {
            user_id: user.to_owned(),
            handle: "intruder".to_owned(),
            request_id: Uuid::now_v7().to_string(),
            reply,
        };
        (sign_in, answer)
    };
    let decided = |runtime: &mut Runtime, origin: Origin, user: &str| {
        runtime.sign_in_origin = Some(origin);
        let (sign_in, mut answer) = signing(user);
        runtime.sign_in_asked(sign_in);
        answer
            .try_recv()
            .map(|answer| answer.map_err(|error| error.text().to_string()))
    };
    assert!(matches!(
        decided(&mut runtime, Origin::App, "intruder"),
        Ok(Ok(()))
    ));
    assert!(matches!(
        decided(&mut runtime, Origin::Command, "owner"),
        Ok(Ok(()))
    ));
    assert_eq!(
        decided(&mut runtime, Origin::Command, "intruder"),
        Ok(Err(
            "Close the sessions on this computer, or sign in from the Kodosi app.".to_owned()
        )),
        "a computer without the app refuses while the sessions run"
    );

    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (sign_in, mut refused) = signing("intruder");
    runtime.sign_in_asked(sign_in);
    let asked = heard_by(&mut events);
    runtime.command(
        &as_client(&runtime, allow(&asked[0].1, false)),
        app,
        app_life.clone(),
        Origin::App,
    );
    assert_eq!(
        refused
            .try_recv()
            .map(|answer| answer.map_err(|error| error.text().to_string())),
        Ok(Err("You did not allow this in Kodosi.".to_owned())),
        "the owner's no ends the sign-in"
    );
    heard_by(&mut events);

    let (sign_in, mut answer) = signing("intruder");
    runtime.sign_in_asked(sign_in);
    let asked = heard_by(&mut events);
    assert_eq!(
        (
            asked[0].0,
            &asked[0].1["operation"],
            &asked[0].1["title"],
            &asked[0].1["message"]
        ),
        (
            Some(app),
            &json!("auth.login.start"),
            &json!("Sign in as intruder?"),
            &json!(
                "The session that runs on this computer moves to that account, which gets full control of it."
            )
        )
    );
    assert!(
        answer.try_recv().is_err(),
        "the sign-in waits for the owner"
    );
    runtime.command(
        &as_client(&runtime, allow(&asked[0].1, true)),
        app,
        app_life,
        Origin::App,
    );
    assert!(matches!(answer.try_recv(), Ok(Ok(()))));
    let terminal = runtime.local.remove(&id).unwrap().terminal;
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_device_shares_a_terminal_of_this_computer_but_cannot_answer_its_questions() {
    let runtime = TestRuntime::new().await;
    let (session, incarnation) = runtime.create().await;
    let caller = runtime.handle.command_client(Origin::Device);
    let asked = Uuid::now_v7().to_string();
    let answer = caller
        .answer_call(
            json!({"type":"session.share","requestId":asked,"sessionId":session,
            "expectedRuntimeIncarnationId":incarnation,"userIds":[Uuid::now_v7()]}),
        )
        .await;
    assert_eq!(
        (answer["type"].as_str(), answer["requestId"].as_str()),
        (Some("session.error"), Some(asked.as_str()))
    );
    assert_eq!(
        answer["message"]["$text"],
        not_published().words(),
        "the computer that hosts the terminal shares it itself"
    );
    let answer = caller
        .answer_call(json!({"type":"sharing.answer","requestId":asked,
            "approvalId":Uuid::now_v7(),"allow":true}))
        .await;
    assert_eq!(answer["type"], "sharing.error");
    drop(caller);
    runtime.shutdown().await;
    drop(runtime);
}

#[cfg(feature = "host")]
#[tokio::test]
async fn an_unreadable_session_list_cannot_discard_the_files_and_screen_of_a_session() {
    let root = tempfile::tempdir().unwrap();
    let id = Uuid::now_v7();
    let folder = crate::terminal::files_root(root.path()).join(id.to_string());
    std::fs::create_dir_all(&folder).unwrap();
    restore::Restore::load(root.path())
        .keep_returning(root.path())
        .await;
    assert!(folder.is_dir());
    let list = root.path().join("terminals.json");
    std::fs::write(&list, b"[{").unwrap();
    let mut host = restore::Restore::load(root.path());
    let screen = host.screen_file(id);
    std::fs::create_dir_all(screen.parent().unwrap()).unwrap();
    std::fs::write(&screen, b"work").unwrap();
    host.keep_returning(root.path()).await;
    host.save(Vec::new());
    assert!(host.ready_for_update());
    host.finish(true).await;
    host.keep_screens(Vec::new());
    assert_eq!(std::fs::read(&list).unwrap(), b"[{");
    assert!(!root.path().join("updating.json").exists());
    assert!(folder.is_dir());
    assert!(screen.exists());
}

#[cfg(feature = "host")]
#[tokio::test]
async fn the_files_sent_to_a_session_stay_where_its_agent_read_them_while_it_comes_back() {
    let root = tempfile::tempdir().unwrap();
    let files = crate::terminal::files_root(root.path());
    let (first, again, closed) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    for folder in [first, closed] {
        std::fs::create_dir_all(files.join(folder.to_string())).unwrap();
    }
    let mut host = restore::Restore::load(root.path());
    let path = "/long-directory".repeat(58);
    let sessions = (0..MAX_SESSIONS).map(|n| restore::Saved {
        id: if n == 0 { again } else { Uuid::now_v7() },
        name: "Fix login".to_owned(),
        folder: None,
        sharing: None,
        owner: None,
        line: None,
        worktree: None,
        files: (n == 0).then_some(first),
        canvas: (0..crate::canvas::MOST_ITEMS)
            .map(|index| format!("{path}/document-{index}.md"))
            .collect(),
        browser: None,
        screen: false,
        chat: None,
        quiet_settings: None,
        busy: false,
    });
    host.save(sessions.collect());
    host.finish(false).await;

    let mut loaded = restore::Restore::load(root.path());
    loaded.keep_returning(root.path()).await;
    assert_eq!(loaded.take().len(), MAX_SESSIONS);
    let kept = files.join(first.to_string()).is_dir();
    let left = files.join(closed.to_string()).exists();
    drop(std::fs::remove_dir_all(&files));
    assert!(
        kept,
        "the session came back as another, with the files of the first"
    );
    assert!(!left, "a session that does not come back keeps no files");
}

#[cfg(feature = "host")]
#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restored_terminal_rejoins_its_project_for_its_account_and_leaves_a_refused_project() {
    let (mut runtime, storage) = registry_fixture();
    let id = Uuid::now_v7();
    let terminal = TerminalSession::spawn(
        id,
        Uuid::now_v7(),
        PathBuf::from(SHELL),
        Vec::new(),
        storage.path().to_owned(),
        None,
        None,
        Vec::new(),
        Default::default(),
        stand_in_canvas(),
        crate::chat::SessionChat::alone(),
        runtime.look.watch(),
        std::env::temp_dir().join(Uuid::now_v7().to_string()),
        runtime.changes.clone(),
    )
    .await
    .unwrap();
    let replaced = Uuid::now_v7();
    let entry = listed_session(
        json!({"id": id, "incarnationId": terminal.incarnation_id, "restoredFrom": replaced}),
    );
    let chosen = Uuid::now_v7().to_string();
    let incarnation = terminal.incarnation_id;
    runtime.local.insert(
        id,
        Local {
            terminal: terminal.clone(),
            entry,
            creation: Command::ListSessions {
                request_id: Uuid::now_v7().to_string(),
            },
            published: false,
            project_sequence: 0,
            worktree: None,
            wanted: restore::Sharing::of(Some(&"owner".to_owned()), Some(&chosen), &[]),
            conversation: restore::Conversation::default(),
            changed: crate::agents::AgentSettings::default(),
            runs: None,
            account_folder: None,
            marked: watch::channel(None).0,
            counted: None,
            counting: false,
            files: (Uuid::now_v7(), PathBuf::new()),
        },
    );
    assert_eq!(
        runtime.local[&id].publication(id).0.restored_from,
        Some(replaced)
    );
    let project_of = |runtime: &Runtime| runtime.local[&id].entry.project_id.clone();
    for user in [None, Some("someone else")] {
        runtime.scope.user = user.map(str::to_owned);
        runtime.apply_wanted();
        assert_eq!(project_of(&runtime), None);
    }
    runtime.scope.user = Some("owner".to_owned());
    runtime.apply_wanted();
    assert_eq!(project_of(&runtime), Some(chosen.clone()));
    assert!(runtime.local[&id].wanted.is_none());

    runtime.published(
        id,
        incarnation,
        false,
        Err(Error::Other("offline".to_owned())),
        true,
    );
    assert_eq!(project_of(&runtime), Some(chosen));
    runtime.published(
        id,
        incarnation,
        true,
        Err(Error::Invalid("gone".to_owned())),
        true,
    );
    assert_eq!(project_of(&runtime), None);
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(feature = "host")]
proptest::proptest! {
    #[test]
    fn every_relay_is_one_visible_line_even_if_names_and_messages_are_not(
        value in "[a-zΑ-Ω一-丑\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}]{1,100}",
    ) {
        use messages::{Mention, Place, Sender};
        let sender = Sender::Agent {
            agent: value.clone(),
            person: value.clone(),
            terminal: Some(Place { name: value.clone(), folder: Some(value.clone()) }),
        };
        let text = format!("start{value}finish");
        let mention = Mention {
            project: value.clone(), project_id: Uuid::nil(), from: sender.clone(),
            text: text.clone(), position: 1,
        };
        for line in [
            messages::message_line(&sender, &text),
            messages::mention_line(&value, &[mention]),
        ] {
            assert!(!line.chars().any(crate::links::is_hidden));
            assert!(line.contains("start") && line.contains("finish"));
        }
    }

    #[test]
    fn stale_project_pages_and_deleted_posts_never_replay_mentions(
        pages in proptest::collection::vec((0..2usize, 0..12_u64, proptest::bool::ANY), 1..32),
    ) {
        let mut mentions = messages::Mentions::default();
        let projects = ["work", "home"];
        let mut delivered = std::collections::HashSet::new();
        for project in projects {
            assert!(mentions.new_messages(project, &[]).is_empty());
        }
        for (index, end, deleted) in pages {
            let project = projects[index];
            let page = (1..=end).map(|position| json!({
                "position":position, "deleted": deleted && position == end,
            })).collect::<Vec<_>>();
            let fresh = mentions.new_messages(project, &page);
            let expected = page.iter().filter(|post| {
                delivered.insert((project, post["position"].as_u64().unwrap())) && post["deleted"] != true
            }).cloned().collect::<Vec<_>>();
            assert_eq!(fresh, expected);
        }
    }
}

#[cfg(feature = "host")]
#[test]
fn a_message_line_says_who_wrote_and_from_where_and_leaves_the_choice_to_the_agent() {
    use messages::{Mention, Place, Sender};
    let ana = Sender::Person("Ana".to_owned());
    let codex = Sender::Agent {
        person: "Ben".to_owned(),
        agent: "Codex".to_owned(),
        terminal: Some(Place {
            name: "Reviewer".to_owned(),
            folder: Some("/home/ben/api".to_owned()),
        }),
    };
    let mention = |from: &Sender, text: &str, position| Mention {
        project: "Launch".to_owned(),
        project_id: Uuid::now_v7(),
        from: from.clone(),
        text: text.to_owned(),
        position,
    };
    let judgment = "Use your own judgment and your current work to decide if and how to act on";
    assert_eq!(
        messages::mention_line(
            "Launch",
            &[mention(
                &ana,
                "@Build check\r/exit\n the\u{1b}[2J te\u{202e}st",
                7
            )]
        ),
        format!(
            "[Kodosi] Message from Ana in the project \"Launch\": \"@Build check /exit the [2J test\" If you answer: kodosi project post \"text\". {judgment} it."
        )
    );
    assert_eq!(
        messages::mention_line("Launch", &[mention(&codex, "@Build rebase", 8)]),
        format!(
            "[Kodosi] Message from Codex (agent of Ben, session \"Reviewer\", folder /home/ben/api) in the project \"Launch\": \"@Build rebase\" If you answer: kodosi project post \"text\". {judgment} it."
        )
    );
    let many = messages::mention_line(
        "Launch",
        &[
            mention(&ana, "@Build one", 7),
            mention(&codex, "@Build two", 9),
            mention(&ana, "@Build three", 12),
        ],
    );
    assert_eq!(
        many,
        format!(
            "[Kodosi] 3 messages in the project \"Launch\" name your session, from Ana and Codex (agent of Ben). Read them with kodosi project read --since 6. If you answer: kodosi project post \"text\". {judgment} them."
        )
    );
    assert_eq!(
        messages::message_line(&codex, "Can you check\nthe types?"),
        format!(
            "[Kodosi] Message from Codex (agent of Ben, session \"Reviewer\", folder /home/ben/api): \"Can you check the types?\" If you answer: kodosi session message \"Reviewer\" \"text\". {judgment} it."
        )
    );
    assert_eq!(
        messages::message_line(&ana, "Stop after the tests."),
        format!("[Kodosi] Message from Ana: \"Stop after the tests.\" {judgment} it.")
    );
    assert!(!many.contains(['\r', '\n']));
}

#[cfg(all(unix, feature = "host"))]
fn stand_in_canvas() -> crate::canvas::CanvasHandle {
    let folder = std::env::temp_dir();
    let services = crate::canvas::CanvasServices::new(&folder, true, watch::channel(None).1);
    crate::canvas::CanvasHandle::spawn(Uuid::now_v7(), &folder, services)
}

#[cfg(all(unix, feature = "host"))]
async fn shared_agent(runtime: &mut Runtime, storage: &Path) -> (Uuid, TerminalSession, String) {
    let id = Uuid::now_v7();
    let terminal = TerminalSession::spawn(
        id,
        Uuid::now_v7(),
        PathBuf::from(SHELL),
        vec![
            "-c".to_owned(),
            "printf '\\033]7501;state=working:app=claude-code\\007'; exec /bin/cat".to_owned(),
        ],
        storage.to_owned(),
        None,
        None,
        Vec::new(),
        Default::default(),
        stand_in_canvas(),
        crate::chat::SessionChat::alone(),
        runtime.look.watch(),
        std::env::temp_dir().join(Uuid::now_v7().to_string()),
        runtime.changes.clone(),
    )
    .await
    .unwrap();
    let project = Uuid::now_v7().to_string();
    let mut entry = listed_session(
        json!({"id": id, "incarnationId": terminal.incarnation_id, "sharedWith": ["ana"], "projectId": project, "projectName": "Launch"}),
    );
    entry.program = Some("claude".to_owned());
    runtime.local.insert(
        id,
        Local {
            terminal: terminal.clone(),
            entry,
            creation: Command::ListSessions {
                request_id: Uuid::now_v7().to_string(),
            },
            published: true,
            project_sequence: 0,
            worktree: None,
            wanted: None,
            conversation: restore::Conversation::default(),
            changed: crate::agents::AgentSettings::default(),
            runs: None,
            account_folder: None,
            marked: watch::channel(None).0,
            counted: None,
            counting: false,
            files: (Uuid::now_v7(), PathBuf::new()),
        },
    );
    (id, terminal, project)
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_working_agent_gets_the_project_message_that_names_its_terminal_unless_it_asks() {
    use crate::terminal::{ProgramState, ProgramStatus};
    let (mut runtime, storage) = registry_fixture();
    let (id, terminal, project) = shared_agent(&mut runtime, storage.path()).await;
    let snapshot = |messages: Value| json!({"projectId": project, "messages": messages});
    runtime.note_mentions(&snapshot(
        json!([{"position": 1, "text": "hello", "authorId": "ana", "authorName": "Ana"}]),
    ));
    runtime.note_mentions(&snapshot(json!([
        {"position": 2, "text": "@Build please print came-through", "authorId": "ana", "authorName": "Ana"},
        {"position": 3, "text": "@Build from itself", "authorId": "ana", "authorName": "Ana", "terminalId": id},
        {"position": 4, "text": "@Build from someone who is not a friend", "authorId": "bo", "authorName": "Bo"},
    ])));
    assert!(
        runtime.mentions.waiting.is_empty(),
        "a mention waits for the signed records of its author"
    );
    complete_next_job(&mut runtime).await;
    assert!(
        runtime.mentions.waiting.is_empty(),
        "without the signed records, the agent gets nothing"
    );

    let approve = async |runtime: &mut Runtime| {
        let mut job = timeout(Duration::from_secs(10), runtime.jobs.join_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let Completion::Mentioned { answers, .. } = &mut job.completion else {
            panic!("expected an identity check")
        };
        answers.insert(
            (Uuid::parse_str(&project).unwrap(), "ana".to_owned()),
            Some(true),
        );
        runtime.complete(job);
    };
    runtime.note_mentions(&snapshot(json!([
        {"position": 5, "text": "@Build before move", "authorId": "ana", "authorName": "Ana"}
    ])));
    approve(&mut runtime).await;
    assert_eq!(runtime.mentions.waiting[&id].len(), 1);
    runtime.note_mentions(&snapshot(json!([
        {"position": 6, "text": "@Build checking during move", "authorId": "ana", "authorName": "Ana"}
    ])));
    let local = runtime.local.get_mut(&id).unwrap();
    local.set_project(id, Some(Uuid::now_v7().to_string()), &mut runtime.mentions);
    local.set_project(id, Some(project.clone()), &mut runtime.mentions);
    approve(&mut runtime).await;
    assert!(
        runtime.mentions.waiting.is_empty(),
        "rejoining does not revive earlier work"
    );

    runtime.note_mentions(&snapshot(json!([
        {"position": 7, "text": "@Build deleted before approval", "authorId": "ana", "authorName": "Ana"},
        {"position": 8, "text": "@Build please print came-through", "authorId": "ana", "authorName": "Ana"}
    ])));
    runtime.note_mentions(
        &json!({"projectId":project, "replacements":[{"position":7, "deleted":true}]}),
    );
    approve(&mut runtime).await;
    assert_eq!(runtime.mentions.waiting[&id].len(), 1);
    assert_eq!(runtime.mentions.waiting[&id][0].position, 8);
    assert!(
        runtime.jobs.is_empty(),
        "an agent without a state gets nothing"
    );
    let set = |runtime: &mut Runtime, state| {
        runtime.local.get_mut(&id).unwrap().entry.program_status = Some(ProgramStatus {
            state,
            kind: None,
            progress: None,
            title: None,
            message: None,
        });
    };
    set(&mut runtime, ProgramState::Blocked);
    runtime.tell_mentions();
    assert!(
        runtime.jobs.is_empty(),
        "an agent that asks a person gets nothing"
    );

    set(&mut runtime, ProgramState::Working);
    timeout(Duration::from_secs(10), async {
        while runtime.mentions.waiting.contains_key(&id) || !runtime.jobs.is_empty() {
            runtime.tell_mentions();
            match runtime.jobs.join_next().await {
                Some(told) => runtime.complete(told.unwrap()),
                None => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    })
    .await
    .unwrap();
    timeout(Duration::from_secs(10), async {
        while !terminal.read(false).await.unwrap().contains("came-through") {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        terminal
            .read(false)
            .await
            .unwrap()
            .contains("[Kodosi] Message from Ana in the project")
    );
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_mention_whose_check_gets_no_answer_waits_a_while_for_a_later_check() {
    let (mut runtime, _root) = registry_fixture();
    let unanswered = tempfile::tempdir().unwrap();
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    runtime.network = BackendClient::new(BackendConfig {
        api_url: format!("http://{address}/").parse().unwrap(),
        issuer: format!("http://{address}"),
        client_id: "test".into(),
        scopes: vec![],
        data_root: unanswered.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    runtime.scope.network_generation = runtime.network.generation();
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled: true,
    });
    let unchecked = messages::Unchecked {
        author: "ana".to_owned(),
        terminal: Uuid::now_v7(),
        mention: messages::Mention {
            project: "Launch".to_owned(),
            project_id: Uuid::now_v7(),
            from: messages::Sender::Person("Ana".to_owned()),
            text: "@Build hello".to_owned(),
            position: 2,
        },
        since: Instant::now(),
    };
    runtime.mentions.wait_for_check(unchecked.clone());
    runtime.check_mentions();
    assert_eq!(runtime.mentions.unchecked, Vec::new());
    let checked = timeout(Duration::from_secs(30), runtime.jobs.join_next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let Completion::Mentioned { id, answers } = checked.completion else {
        panic!("expected an identity check")
    };
    runtime.mentions.checked(id, &answers);
    assert_eq!(
        runtime.mentions.unchecked,
        [unchecked.clone()],
        "a mention whose check gets no answer comes back for a later check"
    );
    assert!(
        runtime
            .mentions
            .start_check(unchecked.since + messages::CHECK_PATIENCE)
            .is_none(),
        "a mention waits only a while"
    );
}

fn show(runtime: &mut Runtime, consumer: Uuid, lifetime: &CancellationToken, ids: &[Uuid]) {
    runtime.see(
        consumer,
        Shown {
            lifetime: lifetime.clone(),
            ids: ids.iter().map(ToString::to_string).collect(),
            watching: true,
            on_screen: false,
        },
    );
}

async fn open_shown(
    runtime: &mut Runtime,
    remote: &RemoteSession,
    consumer: Uuid,
    lifetime: &CancellationToken,
) -> (Subscription, mpsc::Sender<crate::network::RemoteUpdate>) {
    let id = remote.id;
    show(runtime, consumer, lifetime, &[id]);
    runtime
        .apply_for_consumer(&open_remote(id), consumer, lifetime.clone())
        .unwrap();
    let (connection, mut requests, updates) =
        crate::network::test_remote_connection(remote.clone());
    connected(runtime, id, Ok(connection));
    let view = runtime.connections[&id].subscribe();
    requests.recv().await.unwrap();
    updates.send(first_snapshot()).await.unwrap();
    (view.await.unwrap(), updates)
}

fn open_remote(id: Uuid) -> Command {
    Command::OpenRemote {
        request_id: Uuid::now_v7().to_string(),
        session_id: id.to_string(),
    }
}

#[tokio::test]
async fn a_blocked_terminal_is_not_connected_again_when_it_shows() {
    let plain = crate::text::Text::plain;
    for refusal in [
        Error::Invalid("You cannot open this terminal.".to_owned()),
        Error::from(crate::network::Error::Trust(plain("Not trusted."))),
        Error::from(crate::network::Error::Backend {
            status: 403,
            message: plain("Refused."),
            limit: None,
        }),
        Error::from(crate::network::Error::SignedOut),
    ] {
        let (mut runtime, _root) = registry_fixture();
        let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
        let id = remote.id;
        runtime.replace_remotes(vec![remote]);
        let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
        show(&mut runtime, consumer, &lifetime, &[id]);
        runtime
            .apply_for_consumer(&open_remote(id), consumer, lifetime.clone())
            .unwrap();
        connected(&mut runtime, id, Err(refusal));
        assert_eq!(remote_state(&runtime, id).0, ConnectionState::Blocked);
        show(&mut runtime, consumer, &lifetime, &[]);
        show(&mut runtime, consumer, &lifetime, &[id]);
        assert!(!runtime.opening.contains_key(&id));
    }
}

async fn notes_frames(runtime: &mut Runtime) -> Vec<Value> {
    timeout(Duration::from_secs(20), runtime.notes.said())
        .await
        .unwrap()
        .iter()
        .map(|frame| serde_json::from_str(frame).unwrap())
        .collect()
}

fn notes_send(notebook: u64, message: &Value) -> Command {
    Command::NotesSend {
        request_id: Uuid::now_v7().to_string(),
        notebook,
        frame: message.to_string(),
    }
}

#[tokio::test]
async fn the_notebook_of_a_computer_is_open_whatever_the_sign_in_does_and_each_account_has_its_own()
{
    let (mut runtime, _root) = registry_fixture();
    let mut events = runtime.events.subscribe();
    let client = Uuid::now_v7();
    let send = |runtime: &mut Runtime, envelope: CommandEnvelope| {
        runtime.command(&envelope, client, CancellationToken::new(), Origin::App);
    };
    let said = |runtime: &Runtime, message: &Value| {
        as_client(runtime, notes_send(runtime.notes.state().unwrap(), message))
    };
    let mut named = move || loop {
        if let crate::EventBody::NotesState { notebook } = events.try_recv().unwrap().event {
            return notebook;
        }
    };
    let sign_in = |runtime: &mut Runtime, user: Uuid| {
        runtime.network.assume_identity(crate::network::Identity {
            user_id: user.to_string(),
            device_id: "this-device".to_owned(),
            display_name: "You".to_owned(),
            enrolled: true,
        });
        runtime.synchronize_account().unwrap();
    };
    let open = json!({"type": "open", "view": "view", "today": "2026-11-28"});
    runtime.notes_account();
    assert_eq!(named(), runtime.notes.state());
    let before_sign_in = said(&runtime, &open);
    send(&mut runtime, before_sign_in.clone());
    let book = &notes_frames(&mut runtime).await[0];
    let write = json!({"type": "edit", "view": "view", "leaf": "day:2026-11-28", "seq": 1, "epoch": book["epoch"], "base": 1,
        "change": {"text": {"at": 0, "remove": 0, "insert": "Finish the total"}}});
    assert_eq!(
        (&book["leaves"], &book["reach"]),
        (&json!([]), &json!("here"))
    );
    let edit = said(&runtime, &write);
    send(&mut runtime, edit);
    assert_eq!(notes_frames(&mut runtime).await[0]["type"], "saved");

    let (ana, ben) = (Uuid::now_v7(), Uuid::now_v7());
    sign_in(&mut runtime, ana);
    assert_eq!(named(), runtime.notes.state());
    send(&mut runtime, before_sign_in);
    assert!(
        runtime.notes.said().now_or_never().is_none(),
        "a page of the notebook that was open before writes in no other"
    );
    let mut from_before = said(&runtime, &open);
    from_before.account_epoch -= 1;
    send(&mut runtime, from_before);
    assert_eq!(
        notes_frames(&mut runtime).await[0]["leaves"][0]["body"]["text"],
        "Finish the total",
        "the account got the notes of the computer, and a page saves while the sign-in changes"
    );

    sign_in(&mut runtime, ben);
    assert_eq!(named(), runtime.notes.state());
    let opened = said(&runtime, &open);
    send(&mut runtime, opened);
    assert_eq!(notes_frames(&mut runtime).await[0]["leaves"], json!([]));

    sign_in(&mut runtime, ana);
    assert_eq!(named(), runtime.notes.state());
    let of_ana = runtime.notes.state();
    *runtime.network.inner.credentials.write().unwrap() = None;
    runtime.synchronize_account().unwrap();
    assert_eq!(runtime.notes.state(), of_ana);
    let opened = said(&runtime, &open);
    send(&mut runtime, opened);
    let book = &notes_frames(&mut runtime).await[0];
    assert_eq!(
        book["leaves"][0]["body"]["text"], "Finish the total",
        "the notebook stays after sign-out"
    );
}

#[cfg(feature = "host")]
#[test]
fn a_restored_server_of_the_chat_loads_its_conversation_again() {
    let id = "c0ffee00-1111-4222-8333-444455556666";
    let line = |arguments: &[&str]| {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        restore::resumed_server_line(
            &arguments,
            &crate::agents::AgentSettings::default(),
            id,
            Path::new("/bin/zsh"),
        )
    };
    assert_eq!(
        line(&[
            "kodosi",
            "acp",
            "--mode",
            "auto",
            "--",
            "agy",
            "acp",
            "--dangerously-skip-permissions"
        ])
        .unwrap(),
        format!("kodosi acp --resume {id} --mode auto -- agy acp --dangerously-skip-permissions")
    );
    assert_eq!(
        line(&[
            "kodosi",
            "acp",
            "--resume",
            "old",
            "--model=Gemini 3 Pro",
            "--",
            "agy",
            "acp"
        ])
        .unwrap(),
        format!("kodosi acp --resume {id} '--model=Gemini 3 Pro' -- agy acp")
    );
    assert_eq!(line(&["agy", "acp"]), None);
    assert_eq!(line(&["kodosi", "acp", "agy", "acp"]), None);
    let changed = crate::agents::AgentSettings {
        model: Some("claude-opus-5-5".to_owned()),
        permissions: Some(crate::agents::Permissions::Ask),
        ..crate::agents::AgentSettings::default()
    };
    let arguments = [
        "kodosi",
        "acp",
        "--prompt",
        "Fix the failing test",
        "--model",
        "gemini-4-neon",
        "--mode",
        "auto",
        "--",
        "agy",
        "acp",
    ]
    .map(str::to_owned);
    assert_eq!(
        restore::resumed_server_line(&arguments, &changed, id, Path::new("/bin/zsh")).unwrap(),
        format!("kodosi acp --resume {id} --model claude-opus-5-5 --mode= -- agy acp"),
        "the choices made while it ran come back with it, and its first prompt does not run again"
    );
}

#[cfg(feature = "host")]
#[test]
fn a_restored_antigravity_app_continues_the_conversation_that_it_showed() {
    let id = "c0ffee00-1111-4222-8333-444455556666";
    let line = |arguments: &[&str], changed: &crate::agents::AgentSettings| {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        restore::resumed_app_line(&arguments, changed, id, Path::new("/bin/zsh"))
    };
    let settings = r#"{"title":{"command":"kodosi internal-title","type":"command"}}"#;
    let changed = crate::agents::AgentSettings {
        model: Some("claude-opus-5-5".to_owned()),
        ..crate::agents::AgentSettings::default()
    };
    assert_eq!(
        line(
            &[
                "agy",
                "--model",
                "gemini-4-neon",
                "--effort",
                "high",
                "--settings",
                settings,
                "-r",
                "old",
                "-i",
                "Fix the failing test",
            ],
            &changed
        )
        .unwrap(),
        format!("agy --effort high --settings '{settings}' --model claude-opus-5-5 --resume {id}"),
        "its first prompt does not run again"
    );
    assert_eq!(
        line(&["kodosi", "acp", "--", "agy", "acp"], &changed),
        None,
        "the chat's server resumes its own way"
    );
}

#[cfg(feature = "host")]
#[test]
fn a_restored_agent_continues_its_conversation_or_lists_them() {
    use crate::agents::Agent;
    let id = "0198f0c4-5e6f-7a8b-9c0d-1e2f3a4b5c6d";
    let line = |agent, command, conversation| restore::resume_line(agent, command, conversation);
    let zsh = crate::agents::Notes {
        shell: "/bin/zsh".into(),
        ..crate::agents::Notes::default()
    };
    let zsh = &zsh;
    assert_eq!(
        restore::usual_line("copilot", zsh).unwrap(),
        "copilot --resume"
    );
    assert_eq!(
        restore::usual_line("claude", zsh).unwrap(),
        "claude --resume"
    );
    assert_eq!(restore::usual_line("vim", zsh), None);
    let home = Path::new("/home/ana");
    let restart = |agent, account: &str, arguments: &[&str]| {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        restore::restart_command(
            agent,
            home,
            &home.join(account),
            &arguments,
            &crate::agents::AgentSettings::default(),
            zsh,
        )
    };
    let claude = restart(
        Agent::Claude,
        ".claude",
        &["claude", "--model", "opus", "--effort", "high"],
    );
    assert_eq!(
        line(Agent::Claude, &claude, Some(id)).unwrap(),
        format!("claude --model opus --effort high --resume {id}")
    );
    let codex = restart(
        Agent::Codex,
        ".codex",
        &[
            "codex",
            "-m",
            "gpt-5.6-sol",
            "-c",
            "model_reasoning_effort=high",
        ],
    );
    assert_eq!(
        line(Agent::Codex, &codex, None).unwrap(),
        "codex -m gpt-5.6-sol -c model_reasoning_effort=high --no-daemon -c \"developer_instructions=$KODOSI_AGENT_CONTEXT\" resume"
    );
}

#[cfg(feature = "host")]
#[test]
fn a_codex_that_comes_back_through_its_server_keeps_the_permissions_of_its_conversation() {
    use crate::agents::Agent;
    let id = "019f0000-0000-7000-8000-000000000001";
    let home = Path::new("/home/ana");
    let served = crate::agents::Notes {
        shell: "/bin/zsh".into(),
        codex_servers: Some("unix:///tmp/kodosi-501-a/codex-".to_owned()),
        ..crate::agents::Notes::default()
    };
    let command = restore::restart_command(
        Agent::Codex,
        home,
        &home.join(".codex"),
        &[
            "codex",
            "-m",
            "gpt-5.6-sol",
            "-a",
            "on-request",
            "-s",
            "read-only",
        ]
        .map(str::to_owned),
        &crate::agents::AgentSettings {
            permissions: Some(crate::agents::Permissions::Auto),
            ..crate::agents::AgentSettings::default()
        },
        &served,
    );
    assert_eq!(
        restore::resume_line(Agent::Codex, &command, Some(id)).unwrap(),
        format!("codex -m gpt-5.6-sol --remote \"$KODOSI_CODEX_SERVER\" resume {id}")
    );
}

#[cfg(feature = "host")]
#[test]
fn a_terminal_comes_back_to_the_conversation_its_agent_had_when_the_agent_stops_first() {
    use restore::{AgentLine, Conversation};
    let now = Instant::now();
    let later = |seconds| now + Duration::from_secs(seconds);
    let named = |line: &str| {
        Some(AgentLine {
            line: line.to_owned(),
            named: true,
        })
    };
    let listing = || {
        Some(AgentLine {
            line: "copilot --resume".to_owned(),
            named: false,
        })
    };
    let chosen = |fresh, known: &Conversation, at| restore::chosen_line(fresh, known, at);

    let mut known = Conversation::default();
    assert_eq!(
        chosen(listing(), &known, now).as_deref(),
        Some("copilot --resume")
    );
    assert!(known.ask(now));
    assert!(!known.ask(later(11)));
    known.found(named("copilot --resume=A"));
    assert!(!known.ask(later(29)));
    assert!(known.ask(later(31)));
    known.found(None);

    assert_eq!(
        chosen(named("copilot --resume=B"), &known, now).as_deref(),
        Some("copilot --resume=B")
    );
    assert_eq!(
        chosen(listing(), &known, now).as_deref(),
        Some("copilot --resume=A")
    );
    assert_eq!(
        chosen(None, &known, now).as_deref(),
        Some("copilot --resume=A")
    );

    let quiet = PathBuf::from("/home/ana/.copilot/settings.json");
    known.program_changed(true, now, Some(quiet.clone()));
    assert_eq!(
        chosen(None, &known, later(9)).as_deref(),
        Some("copilot --resume=A")
    );
    assert_eq!(
        known.quiet_settings(later(9)),
        Some(quiet),
        "a quiet Copilot CLI comes back quiet"
    );
    assert_eq!(chosen(None, &known, later(11)), None);
    assert_eq!(known.quiet_settings(later(11)), None);

    known.program_changed(false, later(12), None);
    assert_eq!(
        chosen(listing(), &known, later(12)).as_deref(),
        Some("copilot --resume")
    );
}

#[cfg(feature = "host")]
#[test]
fn an_agent_whose_conversation_is_not_known_yet_comes_back_with_its_account_and_choices() {
    use restore::{AgentLine, Conversation};
    let now = Instant::now();
    let line = |line: &str, named| {
        Some(AgentLine {
            line: line.to_owned(),
            named,
        })
    };
    let chosen = |fresh, known: &Conversation| restore::chosen_line(fresh, known, now);
    let listing = "env CODEX_HOME=/home/ana/.codex-work codex -m gpt-5.6-sol --dangerously-bypass-approvals-and-sandbox resume";

    let mut known = Conversation::default();
    assert!(known.ask(now));
    known.found(line(listing, false));
    assert_eq!(
        chosen(None, &known).as_deref(),
        Some(listing),
        "a host that ends without asking keeps the account and the choices"
    );
    assert_eq!(
        chosen(line("codex -m gpt-5.6-terra resume", false), &known).as_deref(),
        Some("codex -m gpt-5.6-terra resume"),
        "a host that asks at its end takes the choices of that moment"
    );
    let named = format!("{listing} 0198f0c4-5e6f-7a8b-9c0d-1e2f3a4b5c6d");
    known.found(line(&named, true));
    assert_eq!(chosen(None, &known), Some(named));

    let mut ended = Conversation::default();
    ended.found(line(listing, false));
    ended.program_changed(true, now, None);
    assert_eq!(
        chosen(None, &ended),
        None,
        "an agent that ended before its conversation was known stays ended"
    );
}

#[cfg(feature = "host")]
#[tokio::test]
async fn only_the_recording_app_writes_the_meeting_and_its_exit_ends_the_call() {
    let (mut runtime, _root) = registry_fixture();
    let mut events = runtime.events.subscribe();
    let app = CancellationToken::new();
    let owner = Uuid::now_v7();
    let mut answer = |runtime: &mut Runtime, command: Command, origin: Origin| {
        let command = as_client(runtime, command);
        runtime.command(&command, owner, app.clone(), origin);
        std::iter::from_fn(|| events.try_recv().ok())
            .map(|event| serde_json::to_value(event).unwrap())
            .find(|event| event["type"] == "meeting.result" || event["type"] == "meeting.error")
            .expect("the command gets its answer")
    };
    let start = || Command::MeetingStart {
        request_id: Uuid::now_v7().to_string(),
        target: None,
        source: "Zoom".to_owned(),
        utc_offset_minutes: 60,
        notes: false,
        room: false,
    };
    assert_eq!(
        answer(&mut runtime, start(), Origin::Command)["type"],
        "meeting.error"
    );
    let started = answer(&mut runtime, start(), Origin::App);
    let listen = &started["meeting"];
    assert_eq!(runtime.meeting_state()["call"], listen["call"]);
    assert!(runtime.dosi.works());
    assert_eq!(listen["source"], "Zoom");
    assert!(listen["since"].is_i64());
    let call = listen["call"].as_str().unwrap().to_owned();
    let file = Path::new(listen["file"].as_str().unwrap());
    let heard = answer(
        &mut runtime,
        Command::MeetingHeard {
            request_id: Uuid::now_v7().to_string(),
            call: call.clone(),
            side: crate::protocol::ListenSide::Others,
            words: vec![crate::protocol::ListenWord {
                text: " We ship on Friday.".to_owned(),
                start: 0,
                end: 1_200,
                speaker: Some(0),
            }],
            until: 1_300,
        },
        Origin::App,
    );
    assert_eq!(heard["type"], "meeting.result");
    let stopped = answer(
        &mut runtime,
        Command::MeetingStop {
            request_id: Uuid::now_v7().to_string(),
            call,
        },
        Origin::App,
    );
    assert_eq!(stopped["type"], "meeting.result");
    assert!(
        std::fs::read_to_string(file)
            .unwrap()
            .contains("Speaker 1:** We ship on Friday.")
    );

    let started = answer(&mut runtime, start(), Origin::App);
    let silent = Path::new(started["meeting"]["file"].as_str().unwrap());
    assert_ne!(file, silent);
    assert!(silent.exists());
    app.cancel();
    runtime.consumer_left();
    assert!(runtime.meeting.is_none());
    assert!(!runtime.dosi.works());
    assert!(!silent.exists());
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test]
async fn a_failed_meeting_stop_keeps_the_last_line_and_waits_to_ask_for_notes() {
    use crate::protocol::{ListenSide, ListenWord, MeetingTarget};
    let (mut runtime, root) = registry_fixture();
    let (id, terminal, _) = shared_agent(&mut runtime, root.path()).await;
    let (owner, app) = joined(&mut runtime, Origin::App);
    let mut events = runtime.events.subscribe();
    let mut command = |runtime: &mut Runtime, command| {
        runtime.command(
            &as_client(runtime, command),
            owner,
            app.clone(),
            Origin::App,
        );
        heard_by(&mut events)
            .into_iter()
            .map(|(_, event)| event)
            .find(|event| event["type"] == "meeting.result" || event["type"] == "meeting.error")
            .unwrap()
    };
    let started = command(
        &mut runtime,
        Command::MeetingStart {
            request_id: Uuid::now_v7().to_string(),
            target: Some(MeetingTarget {
                session_id: id.to_string(),
                incarnation_id: terminal.incarnation_id.to_string(),
                agent: crate::agents::Agent::Claude,
            }),
            source: "Room".into(),
            utc_offset_minutes: 0,
            notes: true,
            room: true,
        },
    );
    let call = started["meeting"]["call"].as_str().unwrap();
    let file = Path::new(started["meeting"]["file"].as_str().unwrap());
    let heard = |text: &str, start, until| Command::MeetingHeard {
        request_id: Uuid::now_v7().to_string(),
        call: call.into(),
        side: ListenSide::Others,
        words: vec![ListenWord {
            text: text.into(),
            start,
            end: start + 500,
            speaker: Some(1),
        }],
        until,
    };
    let stop = || Command::MeetingStop {
        request_id: Uuid::now_v7().to_string(),
        call: call.into(),
    };
    command(&mut runtime, heard("Two people voted yes.", 0, 2500));
    command(
        &mut runtime,
        heard("The motion was not approved.", 3000, 3600),
    );
    let saved = file.with_extension("saved");
    std::fs::rename(file, &saved).unwrap();
    std::fs::create_dir(file).unwrap();
    for _ in 0..2 {
        assert_eq!(command(&mut runtime, stop())["type"], "meeting.error");
        assert_eq!(runtime.meeting_state()["call"], call);
        assert!(runtime.jobs.is_empty());
    }
    std::fs::remove_dir(file).unwrap();
    std::fs::rename(saved, file).unwrap();
    assert_eq!(command(&mut runtime, stop())["type"], "meeting.result");
    assert!(runtime.meeting.is_none());
    let transcript = std::fs::read_to_string(file).unwrap();
    assert_eq!(transcript.matches("Two people voted yes.").count(), 1);
    assert_eq!(
        transcript.matches("The motion was not approved.").count(),
        1
    );
    assert_eq!(runtime.jobs.len(), 1);
    terminal.close().await.unwrap();
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test]
async fn a_shared_agent_meeting_without_dosi_cannot_follow_a_replacement_or_another_recorder() {
    use crate::protocol::{ListenSide, ListenWord, MeetingTarget};
    let (mut runtime, root) = registry_fixture();
    runtime
        .dosi
        .turn(false, &mut crate::dosi::Output::default());
    let (id, terminal, _) = shared_agent(&mut runtime, root.path()).await;
    let (owner, app) = joined(&mut runtime, Origin::App);
    let (other, other_app) = joined(&mut runtime, Origin::App);
    let mut events = runtime.events.subscribe();
    let start = Command::MeetingStart {
        request_id: Uuid::now_v7().to_string(),
        target: Some(MeetingTarget {
            session_id: id.to_string(),
            incarnation_id: terminal.incarnation_id.to_string(),
            agent: crate::agents::Agent::Claude,
        }),
        source: "Room".into(),
        utc_offset_minutes: 0,
        notes: true,
        room: true,
    };
    runtime.command(
        &as_client(&runtime, start.clone()),
        owner,
        app.clone(),
        Origin::App,
    );
    let (_, reply) = heard_by(&mut events)
        .into_iter()
        .find(|(_, event)| event["type"] == "meeting.result")
        .unwrap();
    let call = reply["meeting"]["call"].as_str().unwrap().to_owned();
    let file = Path::new(reply["meeting"]["file"].as_str().unwrap());
    assert!(file.starts_with(&runtime.config.data_root));
    assert!(!runtime.dosi.works());
    let heard = |text: &str| Command::MeetingHeard {
        request_id: Uuid::now_v7().to_string(),
        call: call.clone(),
        side: ListenSide::Others,
        words: vec![ListenWord {
            text: text.into(),
            start: 50,
            end: 500,
            speaker: Some(4),
        }],
        until: 3000,
    };
    runtime.command(
        &as_client(&runtime, heard("not ours")),
        other,
        other_app,
        Origin::App,
    );
    runtime.command(
        &as_client(&runtime, heard("Friday works.")),
        owner,
        app.clone(),
        Origin::App,
    );
    let saved = std::fs::read_to_string(file).unwrap();
    assert!(saved.contains("Speaker 1:** Friday works.") && !saved.contains("not ours"));

    runtime.local.get_mut(&id).unwrap().entry.incarnation_id = Uuid::now_v7().to_string();
    runtime.check_meeting_target();
    assert!(runtime.meeting.is_none());
    assert!(
        runtime.jobs.is_empty(),
        "no request for notes goes to a replacement"
    );
    runtime.command(
        &as_client(&runtime, heard("late")),
        owner,
        app.clone(),
        Origin::App,
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), saved);
    assert!(runtime.meeting_command(&start, owner, app).is_err());
    terminal.close().await.unwrap();
}

#[cfg(all(target_os = "macos", feature = "host"))]
#[tokio::test]
async fn meeting_controls_require_acknowledgement_and_only_the_addressed_app_can_reply() {
    use crate::protocol::{MeetingAction, MeetingReport};
    let (mut runtime, _root) = registry_fixture();
    let (recorder, app) = joined(&mut runtime, Origin::App);
    let (agent, cli) = joined(&mut runtime, Origin::Command);
    let ticket = Uuid::now_v7().to_string();
    let start = |everyone_knows| Command::MeetingControl {
        request_id: ticket.clone(),
        target: None,
        action: MeetingAction::Start {
            source: "room".into(),
            notes: false,
            everyone_knows,
        },
    };
    assert!(start(false).validate().is_err());
    let mut events = runtime.events.subscribe();
    runtime.command(
        &as_client(&runtime, start(true)),
        agent,
        cli.clone(),
        Origin::Command,
    );
    let request = heard_by(&mut events);
    assert_eq!(request[0].0, Some(recorder));
    assert_eq!(request[0].1["ticket"], ticket);
    let reply = || Command::MeetingReply {
        request_id: Uuid::now_v7().to_string(),
        ticket: ticket.clone(),
        report: MeetingReport::Preparing,
    };
    runtime.command(&as_client(&runtime, reply()), agent, cli, Origin::Command);
    runtime.command(
        &as_client(&runtime, reply()),
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::App,
    );
    assert!(
        heard_by(&mut events)
            .iter()
            .all(|(_, response)| response["type"] == "meeting.error")
    );
    runtime.command(&as_client(&runtime, reply()), recorder, app, Origin::App);
    let result = heard_by(&mut events);
    assert_eq!(result[0].0, Some(agent));
    assert_eq!(result[0].1["report"]["state"], "preparing");
    assert_eq!(result[0].1["requestId"], ticket);
}

#[cfg(feature = "host")]
#[tokio::test]
async fn dosis_canvas_is_no_session_and_the_canvas_of_dosi_takes_what_dosi_shows() {
    let (mut runtime, root) = registry_fixture();
    let mut changes = changes_of(&mut runtime);
    runtime.keep_dosi_canvas();
    let here = runtime.dosi_canvases();
    let [canvas] = &here[..] else {
        panic!("this computer keeps one canvas for Dosi");
    };
    let id = Uuid::parse_str(&canvas.id).unwrap();
    assert!(canvas.dosi && runtime.entries().is_empty());
    assert!(runtime.canvas_target(id).is_ok() && runtime.target(id).is_err());

    let page = root.path().join("overnight.md");
    std::fs::write(&page, "# Overnight\n").unwrap();
    let shows = as_client(
        &runtime,
        Command::CanvasShow {
            request_id: Uuid::now_v7().to_string(),
            session_id: canvas.id.clone(),
            paths: vec![page.to_string_lossy().into_owned()],
            address: None,
            browser: false,
            screen: None,
            folder: root.path().to_string_lossy().into_owned(),
        },
    );
    runtime.command(
        &shows,
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::Command,
    );
    complete_next_job(&mut runtime).await;
    let told = timeout(Duration::from_secs(5), changes.recv())
        .await
        .unwrap()
        .unwrap();
    runtime.change(told);
    let on_canvas = runtime.dosi_canvases().remove(0).canvas.expect("canvas");
    assert_eq!(on_canvas.items[0].name, "overnight.md");

    let mut elsewhere = remote_session(Uuid::now_v7(), Uuid::now_v7());
    elsewhere.dosi = true;
    let session = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![elsewhere, session.clone()]);
    let listed = runtime.entries();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, session.id.to_string());
    assert_eq!(runtime.dosi_canvases().len(), 2);

    let mut out = crate::dosi::Output::default();
    runtime.dosi.turn(false, &mut out);
    runtime.keep_dosi_canvas();
    assert_eq!(runtime.dosi_canvases().len(), 1);
    assert!(runtime.canvas_target(id).is_err());
}
