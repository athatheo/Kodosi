use super::*;

#[tokio::test]
async fn a_busy_restore_waits_for_capacity_and_a_failed_start_keeps_the_session() {
    let (mut runtime, _storage) = registry_fixture();
    let root = &runtime.here.config.data_root;
    let id = Uuid::now_v7();
    let screen = runtime.here.restore.screens.file(id);
    std::fs::create_dir_all(screen.parent().unwrap()).unwrap();
    std::fs::write(&screen, b"Build output").unwrap();
    let list = root.join("terminals.json");
    std::fs::write(&list, json!([{"name":"Build","id":id}]).to_string()).unwrap();
    runtime.here.restore = restore::Restore::load(root);
    for _ in 0..MAX_JOBS {
        runtime.spawn(std::future::pending::<()>(), |_, (), _| {});
    }

    runtime.restore_saved();
    assert!(!runtime.is_back());
    runtime.save_terminals(HashMap::new());
    runtime.here.restore.finish(false).await;
    let saved: Vec<restore::Saved> = serde_json::from_slice(&std::fs::read(list).unwrap()).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, id);
    assert_eq!(std::fs::read(&screen).unwrap(), b"Build output");

    runtime.jobs.shutdown().await;
    let app = joined(&mut runtime, Origin::App);
    let mut events = runtime.clients.listen();
    runtime.here.config.initial_shell = Some(
        runtime
            .here
            .config
            .home
            .join("missing-shell")
            .to_string_lossy()
            .into_owned(),
    );
    runtime.catch_up();
    assert_eq!(runtime.here.creating.len(), 1);
    complete_next_job(&mut runtime).await;
    runtime.catch_up();
    assert!(runtime.here.creating.is_empty() && runtime.here.local.is_empty() && runtime.is_back());
    assert!(heard_by(&mut events).iter().any(|(recipient, event)| {
        *recipient == Some(app.id) && event["type"] == "session.notice"
    }));
    runtime.save_terminals(HashMap::new());
    runtime.here.restore.finish(false).await;
    let mut next = restore::Restore::load(&runtime.here.config.data_root);
    assert_eq!(next.take(), saved);
    assert_eq!(std::fs::read(&screen).unwrap(), b"Build output");

    next.save(Vec::new());
    assert!(screen.exists());
    next.finish(false).await;
    assert!(!screen.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_that_starts_again_gives_its_folders_with_the_first_answer() {
    let storage = tempfile::tempdir().unwrap();
    let folder = kodosi_os::fs::canonicalize(storage.path()).unwrap();
    let mut config = Config::isolated(&folder).unwrap();
    config.initial_shell = Some(SHELL.to_owned());
    let saved = json!([{"id": Uuid::now_v7(), "name": "Build", "folder": folder}]);
    std::fs::create_dir_all(&config.data_root).unwrap();
    std::fs::write(config.data_root.join("terminals.json"), saved.to_string()).unwrap();
    let handle = crate::runtime::start(config).await.unwrap();
    let app = handle.command_client(Origin::App);
    let (seen, _) = app.observe().await.unwrap();
    let restore = CommandEnvelope {
        account_user_id: seen[0].account_user_id.clone(),
        account_epoch: seen[0].account_epoch,
        computer: None,
        command: Command::RestoreSessions {
            request_id: Uuid::now_v7().to_string(),
        },
    };
    let device = handle.command_client(Origin::Device);
    let asked = json!({"type": "session.details", "requestId": Uuid::now_v7()});
    let (answer, ()) = tokio::join!(device.answer_call(asked), async {
        app.try_send(restore).unwrap();
    });
    assert_eq!(
        answer["details"][0]["workingDir"],
        json!(folder),
        "{answer}"
    );
    drop((app, device));
    handle.shutdown().await;
}

#[tokio::test]
async fn an_unreadable_session_list_cannot_discard_the_files_and_screen_of_a_session() {
    let root = tempfile::tempdir().unwrap();
    let id = Uuid::now_v7();
    let folder = crate::files::files_root(root.path()).join(id.to_string());
    std::fs::create_dir_all(&folder).unwrap();
    restore::Restore::load(root.path())
        .keep_returning(root.path())
        .await;
    assert!(folder.is_dir());
    let list = root.path().join("terminals.json");
    std::fs::write(&list, b"[{").unwrap();
    let mut host = restore::Restore::load(root.path());
    let screen = host.screens.file(id);
    std::fs::create_dir_all(screen.parent().unwrap()).unwrap();
    std::fs::write(&screen, b"work").unwrap();
    host.keep_returning(root.path()).await;
    host.save(Vec::new());
    assert!(host.ready_for_update());
    host.finish(true).await;
    assert_eq!(std::fs::read(&list).unwrap(), b"[{");
    assert!(!root.path().join("updating.json").exists());
    assert!(folder.is_dir());
    assert!(screen.exists());
}

#[tokio::test]
async fn the_files_sent_to_a_session_stay_where_its_agent_read_them_while_it_comes_back() {
    let root = tempfile::tempdir().unwrap();
    let files = crate::files::files_root(root.path());
    let (first, again, closed) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    for folder in [first, closed] {
        std::fs::create_dir_all(files.join(folder.to_string())).unwrap();
        std::fs::create_dir_all(super::local::canvas_folder(&files.join(folder.to_string())))
            .unwrap();
    }
    let mut host = restore::Restore::load(root.path());
    let path = "/long-directory".repeat(58);
    let sessions = (0..MAX_SESSIONS).map(|n| restore::Saved {
        id: if n == 0 { again } else { Uuid::now_v7() },
        run: Uuid::now_v7(),
        name: "Fix login".to_owned(),
        folder: None,
        sharing: None,
        owner: None,
        line: None,
        conversation: None,
        worktree: None,
        files: (n == 0).then_some(first),
        on_canvas: SavedCanvas {
            files: (0..crate::canvas::MOST_ITEMS)
                .map(|index| format!("{path}/document-{index}.md"))
                .collect(),
            preferred: Some(0),
            ..SavedCanvas::default()
        },
        chat: None,
        busy: false,
        lacks_folder: false,
    });
    host.save(sessions.collect());
    host.finish(false).await;

    let mut loaded = restore::Restore::load(root.path());
    loaded.keep_returning(root.path()).await;
    let returning = loaded.take();
    assert_eq!(returning.len(), MAX_SESSIONS);
    assert_eq!(returning[0].on_canvas.preferred, Some(0));
    assert!(super::local::canvas_folder(&files.join(first.to_string())).is_dir());
    assert!(!super::local::canvas_folder(&files.join(closed.to_string())).exists());
    let kept = files.join(first.to_string()).is_dir();
    let left = files.join(closed.to_string()).exists();
    drop(std::fs::remove_dir_all(&files));
    assert!(
        kept,
        "the session came back as another, with the files of the first"
    );
    assert!(!left, "a session that does not come back keeps no files");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restored_terminal_rejoins_its_project_for_its_account_and_leaves_a_refused_project() {
    let (mut runtime, storage) = registry_fixture();
    let replaced = Uuid::now_v7();
    let fields = json!({"restoredFrom": replaced});
    let (id, terminal) = session_here(&mut runtime, &[], storage.path(), fields).await;
    let (chosen, incarnation) = (Uuid::now_v7().to_string(), terminal.incarnation_id);
    let local = runtime.here.local.get_mut(&id).unwrap();
    local.published = false;
    local.wanted = Some(restore::Sharing {
        owner: "owner".to_owned(),
        project: Some(chosen.clone()),
        people: Vec::new(),
    });
    assert_eq!(
        runtime.here.local[&id]
            .publication(id)
            .session
            .restored_from
            .map(|earlier| earlier.id),
        Some(replaced)
    );
    let project_of = |runtime: &Runtime| runtime.here.local[&id].access.project.clone();
    for user in [None, Some("someone else")] {
        runtime.scope.user = user.map(str::to_owned);
        runtime.apply_wanted();
        assert_eq!(project_of(&runtime), None);
    }
    runtime.scope.user = Some("owner".to_owned());
    runtime.apply_wanted();
    assert_eq!(project_of(&runtime), Some(chosen.clone()));
    assert!(runtime.here.local[&id].wanted.is_none());

    runtime.published(id, incarnation, Err(crate::network::Error::Busy));
    assert_eq!(project_of(&runtime), Some(chosen));
    runtime.published(id, incarnation, Err(refused_by_server()));
    assert_eq!(project_of(&runtime), None);
    terminal.close().await.unwrap();
    drop(terminal);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_is_shared_again_only_when_its_owner_is_back_after_the_sign_in_ended_by_itself() {
    let (mut runtime, storage) = registry_fixture();
    let (id, terminal) = session_here(&mut runtime, &[], storage.path(), json!({})).await;
    let (owner, friend) = (Uuid::now_v7().to_string(), Uuid::now_v7().to_string());
    let sign_in = |runtime: &mut Runtime, user: &str| {
        runtime.network.assume_identity(crate::network::Identity {
            user_id: user.to_owned(),
            device_id: "device".to_owned(),
            display_name: "You".to_owned(),
            enrolled: true,
        });
        runtime.synchronize_account().unwrap();
    };
    let people = |runtime: &Runtime| runtime.here.local[&id].access.people.clone();
    let share = |runtime: &mut Runtime| {
        let local = runtime.here.local.get_mut(&id).unwrap();
        local.access.people = vec![friend.clone()];
    };
    sign_in(&mut runtime, &owner);
    share(&mut runtime);
    runtime.network.assume_ended().await;
    runtime.synchronize_account().unwrap();
    assert!(people(&runtime).is_empty());
    sign_in(&mut runtime, &Uuid::now_v7().to_string());
    assert!(people(&runtime).is_empty());
    runtime.network.assume_ended().await;
    runtime.synchronize_account().unwrap();
    sign_in(&mut runtime, &owner);
    assert_eq!(people(&runtime), [friend.clone()]);

    let sign_out = serde_json::from_value(json!({"type":"auth.logout","requestId":"a"})).unwrap();
    drop(runtime.network.execute(&sign_out, None).await);
    runtime.synchronize_account().unwrap();
    sign_in(&mut runtime, &owner);
    assert!(people(&runtime).is_empty());
    terminal.close().await.unwrap();
    drop(terminal);
}

/// The agents of a computer where `home` belongs to nobody.
#[tokio::test]
async fn a_session_whose_agent_does_not_come_up_comes_back_with_it_the_next_time() {
    let (mut runtime, storage) = registry_fixture();
    let (id, _terminal) = session_here(&mut runtime, &[], storage.path(), json!({})).await;
    let conversation = "019f0000-0000-7000-8000-000000000001";
    let saved: restore::Saved = serde_json::from_value(json!({
        "id": id, "name": "Build", "folder": "/Volumes/missing/project",
        "line": format!("codex resume {conversation}"), "conversation": conversation,
        "chat": "codex", "busy": true
    }))
    .unwrap();
    let list = crate::agents::AgentLine {
        line: "codex resume".to_owned(),
        conversation: None,
    };
    let now = tokio::time::Instant::now();
    let local = runtime.here.local.get_mut(&id).unwrap();
    local.conversation.returns_with(saved.clone());
    local.conversation.program_changed(false, now);
    local.conversation.found(Some(list));
    local.conversation.program_changed(true, now);
    runtime.save_terminals(HashMap::new());
    runtime.here.restore.finish(false).await;

    let mut next = restore::Restore::load(&runtime.here.config.data_root);
    let back = next.take().remove(0);
    assert_eq!(
        (
            back.folder,
            back.line,
            back.conversation,
            back.chat,
            back.busy
        ),
        (
            saved.folder,
            saved.line,
            saved.conversation,
            saved.chat,
            saved.busy
        )
    );
}

fn agents_of_ana() -> (Arc<crate::agents::Launcher>, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let (home, shell) = (Path::new("/home/ana"), Path::new("/bin/zsh"));
    let launcher = crate::agents::Launcher::load(root.path(), home, shell, false);
    (Arc::new(launcher), root)
}

fn front(arguments: &[&str], conversation: Option<&str>) -> crate::agents::Front {
    crate::agents::Front {
        arguments: arguments.iter().map(ToString::to_string).collect(),
        conversation: conversation.map(str::to_owned),
        ..crate::agents::Front::default()
    }
}

#[tokio::test]
async fn a_restored_agent_continues_its_conversation_or_lists_them() {
    use crate::agents::Agent;
    let id = "0198f0c4-5e6f-7a8b-9c0d-1e2f3a4b5c6d";
    let (launcher, _root) = agents_of_ana();
    let usual = |agent: Agent| agent.usual_line_back(&launcher.notes()).unwrap();
    assert_eq!(usual(Agent::Copilot), "copilot --resume");
    assert_eq!(usual(Agent::Claude), "claude --resume");
    let back = async |agent, arguments: &[&str], conversation| {
        let line = launcher.line_back(agent, front(arguments, conversation));
        line.await.unwrap().line
    };
    let claude = ["claude", "--model", "opus", "--effort", "high"];
    assert_eq!(
        back(Agent::Claude, &claude, Some(id)).await,
        format!("claude --model opus --effort high --resume {id}")
    );
    assert_eq!(
        back(Agent::Claude, &["claude"], Some("$(id)")).await,
        "claude --resume '$(id)'"
    );
    // Claude has written nothing before the first message, so it cannot come back to this one.
    let silent = crate::agents::Front {
        silent: true,
        ..front(&claude, Some(id))
    };
    let line = launcher.line_back(Agent::Claude, silent).await.unwrap();
    assert_eq!(line.conversation.as_deref(), Some(id));
    assert_eq!(line.line, "claude --model opus --effort high");
    let codex = [
        "codex",
        "-m",
        "gpt-5.6-sol",
        "-c",
        "model_reasoning_effort=high",
    ];
    assert_eq!(
        back(Agent::Codex, &codex, None).await,
        "codex -m gpt-5.6-sol -c model_reasoning_effort=high --no-daemon -c \"developer_instructions=$KODOSI_AGENT_CONTEXT\" resume"
    );
}

#[tokio::test]
async fn a_codex_that_comes_back_through_its_server_keeps_the_permissions_of_its_conversation() {
    use crate::agents::{Agent, AgentSettings, Permissions};
    let id = "019f0000-0000-7000-8000-000000000001";
    let (launcher, _root) = agents_of_ana();
    launcher.serve_codex("unix:///tmp/kodosi-501-a/codex-".to_owned());
    let words = [
        "codex",
        "-m",
        "gpt-5.6-sol",
        "-a",
        "on-request",
        "-s",
        "read-only",
    ];
    let mut front = front(&words, Some(id));
    front.changed = AgentSettings {
        permissions: Some(Permissions::Auto),
        ..AgentSettings::default()
    };
    assert_eq!(
        launcher.line_back(Agent::Codex, front).await.unwrap().line,
        format!("codex -m gpt-5.6-sol --remote \"$KODOSI_CODEX_SERVER\" resume {id}")
    );
    let silent = crate::agents::Front {
        silent: true,
        ..self::front(&words, Some(id))
    };
    assert_eq!(
        launcher.line_back(Agent::Codex, silent).await.unwrap().line,
        "codex -m gpt-5.6-sol -s read-only -a on-request --remote \"$KODOSI_CODEX_SERVER\"",
        "a new conversation has no permissions of its own"
    );
}
