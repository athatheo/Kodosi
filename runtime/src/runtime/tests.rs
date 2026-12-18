use super::*;
use std::sync::Arc;
use tokio::time::{Instant, timeout};

mod approvals;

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
    let (_socket, _) = timeout(Duration::from_secs(3), listener.accept())
        .await
        .unwrap()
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
            speech: speech::Speech::default(),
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
    runtime.create().await;
    let caller = runtime.handle.command_client(Origin::Device);
    let asked = Uuid::now_v7().to_string();
    let answer = caller
        .answer_call(json!({"type":"folders.list","requestId":asked}))
        .await;
    assert_eq!(answer["type"], "folders.result", "{answer}");
    assert_eq!(answer["requestId"], asked.as_str());
    assert!(answer["folders"]["folders"].is_array());
    let home = &answer["folders"]["home"];
    assert_eq!(answer["folders"]["recent"], json!([home]));
    let opened = caller
        .answer_call(json!({"type":"folders.list","requestId":Uuid::now_v7(),"path":home}))
        .await;
    assert_eq!(&opened["folders"]["path"], home);
    assert_eq!(opened["folders"]["recent"], json!([]));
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
                speech: None,
                languages: vec![],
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
        literal: false,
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
        literal: false,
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
            literal: false,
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
        literal: false,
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
        detail: None,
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

#[cfg(feature = "host")]
#[tokio::test(start_paused = true)]
async fn corrections_wait_for_their_video_and_survive_a_busy_display() {
    use crate::video::{Shown, Took};
    use image::ImageEncoder as _;
    use stream::{FrameKind, detail::Update, viewer::Frame};

    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    let size = [256, 16];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[255, 24, 160].repeat(256),
            16,
            16,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    let tile = |stamp, x| Update::tile(stamp, size, [x, 0, 16, 16], &png).unwrap();
    let early = tile(81, 0);
    frames.send(early.bytes().to_vec()).await.unwrap();
    assert_eq!(
        said(&mut requests).await,
        json!({"type":"detail","tile":[81,0]})
    );
    for (id, kind, changes) in [
        (1, FrameKind::Key, Update::reset(80, size)),
        (
            2,
            FrameKind::Delta,
            Update::clear(81, size, &[[0, 0, 16, 16]]),
        ),
    ] {
        let mut frame = Frame::decode(&picture(id, kind).into()).unwrap();
        frame.detail = Some(changes);
        let data = frame.encode();
        frames.send(data.to_vec()).await.unwrap();
        assert_eq!(watch.shown.recv().await, Some(Shown::Frame(data)));
        watch.took.send(Took::Taken).await.unwrap();
        assert_eq!(said(&mut requests).await, acknowledged(id));
    }

    let burst: Vec<_> = (1..=8).map(|i| tile(81, i * 16)).collect();
    for patch in &burst {
        frames.send(patch.bytes().to_vec()).await.unwrap();
        assert_eq!(
            said(&mut requests).await,
            json!({"type":"detail","tile":patch.receipt().unwrap()})
        );
    }
    for patch in std::iter::once(&early).chain(&burst) {
        assert_eq!(
            watch.shown.recv().await,
            Some(Shown::Detail(patch.bytes().clone()))
        );
    }

    for i in 0..=8 {
        let patch = tile(82, i * 16);
        frames.send(patch.bytes().to_vec()).await.unwrap();
        if i < 8 {
            assert_eq!(
                said(&mut requests).await["tile"],
                json!(patch.receipt().unwrap())
            );
        }
    }
    let mut repair = Frame::decode(&picture(3, FrameKind::Key).into()).unwrap();
    repair.detail = Some(Update::reset(83, size));
    frames.send(repair.encode().to_vec()).await.unwrap();
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(repair.encode()))
    );
    watch.took.send(Took::Taken).await.unwrap();
    assert_eq!(said(&mut requests).await, acknowledged(3));
    assert_eq!(
        said(&mut requests).await["tile"],
        json!(tile(82, 128).receipt().unwrap())
    );
    assert!(watch.shown.try_recv().is_err());
}

#[cfg(feature = "host")]
#[tokio::test(start_paused = true)]
async fn video_receipts_release_obsolete_tiles_without_repainting_a_newer_edit() {
    use crate::video::{Shown, Took};
    use image::ImageEncoder as _;
    use stream::{FrameKind, detail::Update, viewer::Frame};

    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    let size = [48, 32];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[255, 24, 160], 1, 1, image::ExtendedColorType::Rgb8)
        .unwrap();
    let tile = Update::tile(80, size, [0, 0, 1, 1], &png).unwrap();
    let receipt = serde_json::json!({"type": "detail", "tile": [80, 0]});
    for (id, kind, changes) in [
        (1, FrameKind::Key, Update::reset(80, size)),
        (
            2,
            FrameKind::Delta,
            Update::clear(81, size, &[[0, 0, 16, 16]]),
        ),
    ] {
        let mut frame = Frame::decode(&picture(id, kind).into()).unwrap();
        frame.detail = Some(changes);
        let data = frame.encode();
        frames.send(data.to_vec()).await.unwrap();
        frames.send(tile.bytes().to_vec()).await.unwrap();
        assert_eq!(watch.shown.recv().await, Some(Shown::Frame(data)));
        watch.took.send(Took::Taken).await.unwrap();
        assert_eq!(said(&mut requests).await, acknowledged(id));
        assert_eq!(said(&mut requests).await, receipt);
        if id == 1 {
            assert_eq!(
                watch.shown.recv().await,
                Some(Shown::Detail(tile.bytes().clone()))
            );
        }
    }
    let barrier = stream::viewer::json(&serde_json::json!({"tabs":[]}));
    frames.send(barrier.to_vec()).await.unwrap();
    assert_eq!(watch.shown.recv().await, Some(Shown::Message(barrier)));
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

#[cfg(feature = "host")]
#[tokio::test]
async fn shutdown_keeps_the_last_launcher_choice_even_when_the_reply_is_cancelled() {
    use crate::agents::{Agent, AgentChoiceChange, Launcher};

    let (mut runtime, _root) = registry_fixture();
    for agent in [Agent::Claude, Agent::Codex] {
        runtime
            .apply(&Command::ChooseAgent {
                request_id: Uuid::now_v7().to_string(),
                change: AgentChoiceChange::Tab { agent: Some(agent) },
            })
            .unwrap();
    }
    runtime.stop(false).await;

    let config = &runtime.config;
    let reopened = Launcher::load(&config.data_root, &config.home, &commands::shell(config));
    assert_eq!(reopened.choice().agent, Some(Agent::Codex));
}

#[tokio::test]
async fn reordering_visible_sessions_keeps_the_saved_place_of_an_unread_session() {
    let root = tempfile::tempdir().unwrap();
    let mut order = order::Order::load(root.path());
    let mut entries = ["a", "b", "c"].map(|id| session(id, json!({"unread": id == "b"})));
    order.arrange(ANA, &["c".into(), "a".into()], &entries);
    order.saved().await;
    order::Order::load(root.path()).sort(ANA, &mut entries);
    assert_eq!(entries.map(|entry| entry.id), ["c", "b", "a"]);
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

fn joined(runtime: &mut Runtime, origin: Origin) -> (Uuid, CancellationToken) {
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    runtime.know_consumer(consumer, origin, &lifetime);
    (consumer, lifetime)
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
        std::fs::create_dir_all(super::canvas_folder(&files.join(folder.to_string()))).unwrap();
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
        canvas_pick: Some(0),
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
    let returning = loaded.take();
    assert_eq!(returning.len(), MAX_SESSIONS);
    assert_eq!(returning[0].canvas_pick, Some(0));
    assert!(super::canvas_folder(&files.join(first.to_string())).is_dir());
    assert!(!super::canvas_folder(&files.join(closed.to_string())).exists());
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
        use relay::{Mention, Place, Sender};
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
            relay::message_line(&sender, &text),
            relay::mention_line(&[mention]).unwrap(),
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

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_browser_uses_the_owners_sign_ins_only_while_the_session_is_private() {
    let (mut runtime, storage) = registry_fixture();
    let (id, terminal, project) = shared_agent(&mut runtime, storage.path()).await;
    let incarnation = terminal.incarnation_id;
    let generation = runtime.network.generation();
    let scope = runtime.scope.clone();
    for project_id in [None, Some(project)] {
        let joins = project_id.is_some();
        let command = Command::AttachSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: id.to_string(),
            expected_runtime_incarnation_id: incarnation.to_string(),
            project_id: project_id.clone(),
        };
        runtime.administering.insert(id);
        runtime.sharing_changed(&json!({
            "sessionId": id, "incarnationId": incarnation, "sharedWith": [],
            "projectId": project_id, "projectSequence": 1
        }));
        let reply = BackendReply {
            generation,
            user_id: runtime.network.identity().map(|identity| identity.user_id),
            events: Vec::new(),
            answered_later: false,
        };
        runtime.network_completed(&scope, &command, true, generation, Ok(reply));
        assert_eq!(runtime.local[&id].entry.project_id, project_id);
        assert_eq!(terminal.canvas.is_shared(), joins);
    }
    let refused = Err(Error::Invalid("gone".to_owned()));
    runtime.published(id, incarnation, true, refused, true);
    assert!(!terminal.canvas.is_shared());
    terminal.close().await.unwrap();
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
    assert_eq!(
        std::mem::take(&mut runtime.mentions.unchecked).len(),
        1,
        "a check that could not start comes again"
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
        mention: relay::Mention {
            project: "Launch".to_owned(),
            project_id: Uuid::now_v7(),
            from: relay::Sender::Person("Ana".to_owned()),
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
        .frames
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

#[cfg(feature = "host")]
#[tokio::test]
async fn notes_can_only_pick_a_current_picture_from_the_owners_canvas() {
    let (mut runtime, root) = registry_fixture();
    runtime.notes_account();
    let notebook = runtime.notes.state().unwrap();
    runtime.notes_send(
        notebook,
        r#"{"type":"open","view":"v","today":"2026-11-28"}"#,
    );
    assert_eq!(notes_frames(&mut runtime).await[0]["type"], "book");
    runtime.keep_dosi_canvas();
    let sketch = root.path().join("studio.ink.svg");
    std::fs::write(&sketch, "<svg/>").unwrap();
    let show = async |runtime: &mut Runtime| {
        let canvas = runtime.dosi_canvas.as_ref().unwrap();
        let id = canvas.id;
        canvas
            .place
            .canvas
            .show(crate::canvas::Show {
                paths: vec![sketch.clone()],
                address: None,
                browser_as_it_is: false,
                screen: None,
                folder: root.path().to_owned(),
                session: id.to_string(),
                agent: None,
            })
            .await
            .unwrap();
        runtime.sync_dosi_canvas(id);
    };
    show(&mut runtime).await;

    let ask = async |runtime: &mut Runtime, id: Option<&str>| {
        let mut events = runtime.events.subscribe();
        let message = json!({"type":"artwork","view":"v","request":23,"id":id});
        runtime.notes_send(notebook, &message.to_string());
        let answer = timeout(Duration::from_secs(5), runtime.notes.said())
            .await
            .unwrap();
        runtime.notes_answer(answer);
        if !runtime.jobs.is_empty() {
            complete_next_job(runtime).await;
        }
        loop {
            if let crate::EventBody::NotesFrame { frame } = events.try_recv().unwrap().event {
                break serde_json::from_str::<Value>(&frame).unwrap();
            }
        }
    };
    let gallery = ask(&mut runtime, None).await;
    assert_eq!(gallery["items"][0]["name"], "studio.ink.svg", "{gallery}");
    assert!(!gallery.to_string().contains(root.path().to_str().unwrap()));
    let item = gallery["items"][0]["id"].as_str().unwrap();
    assert_eq!(
        ask(&mut runtime, Some(item)).await,
        json!({"type":"artwork","to":"v","request":23,"data":"PHN2Zy8+"})
    );
    assert_eq!(
        ask(&mut runtime, sketch.to_str()).await["data"],
        Value::Null
    );
    std::fs::write(&sketch, "<svg>different revision</svg>").unwrap();
    show(&mut runtime).await;
    assert_eq!(ask(&mut runtime, Some(item)).await["data"], Value::Null);
    runtime.dosi_canvas.as_mut().unwrap().entry.is_owner = false;
    assert_eq!(ask(&mut runtime, None).await["items"], json!([]));
    runtime.stop_dosi_canvas().await;
    runtime.notes.shutdown().await;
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
            incomplete: false,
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
        incomplete: false,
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
