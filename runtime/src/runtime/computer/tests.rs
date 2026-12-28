//! The sessions of this computer: what they keep, and who gets into them.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tokio::{
    sync::broadcast,
    time::{Duration, Instant, timeout},
};

use super::*;
use crate::{
    CommandEnvelope, Event,
    canvas::SavedCanvas,
    network::{BackendReply, Earlier, SessionSharing},
    runtime::tests::*,
    terminal::{NewSession, Subscription, Terminal as _, TerminalSession},
};

mod meetings;
mod mentions;
mod notes;
mod restored;
mod sharing;

impl TestRuntime {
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

async fn created(events: &mut broadcast::Receiver<Event>, request: &str) -> Value {
    timeout(Duration::from_secs(10), async {
        let mut sessions = Value::Null;
        loop {
            let event = serde_json::to_value(events.recv().await.unwrap()).unwrap();
            assert_ne!(event["type"], "command.error", "{event}");
            if event["type"] == "sessions.snapshot" {
                sessions = event["sessions"].clone();
            }
            if event["type"] == "command.result" && event["requestId"] == request {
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

#[cfg(unix)]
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
    assert_eq!(entry["repositoryDir"], folder.to_string_lossy().as_ref());
    assert!(branch_folder.join(".git").exists());

    runtime
        .send(Command::CloseSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: entry["id"].as_str().unwrap().to_owned(),
            expected_runtime_incarnation_id: entry["incarnationId"].as_str().unwrap().to_owned(),
        })
        .await;
    start(&runtime, &folder, "open").await;
    let open_folder = folder.with_file_name("Project-open");
    assert!(open_folder.exists());
    runtime.shutdown().await;
    assert!(!branch_folder.exists());
    assert!(open_folder.exists());
    drop(runtime);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_with_data_of_its_own_writes_nothing_into_the_home_of_the_person() {
    let (storage, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut config =
        Config::isolated(&kodosi_os::fs::canonicalize(storage.path()).unwrap()).unwrap();
    config.home = kodosi_os::fs::canonicalize(home.path()).unwrap();
    config.initial_shell = Some(SHELL.to_owned());
    let dosi = config.dosi_folder();
    crate::dosi::Chat::load(&config.data_root)
        .turn_on(true)
        .unwrap();
    let handle = crate::runtime::start(config).await.unwrap();
    handle.snapshot().await.unwrap();
    handle.shutdown().await;
    assert!(dosi.join("MEMORY.md").is_file(), "Dosi has its folder");
    assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_device_can_change_dosi_choices_but_cannot_read_its_files() {
    let runtime = TestRuntime::new().await;
    let caller = runtime.handle.command_client(Origin::Device);
    let read = |dosi| json!({"type":"agents.read","requestId":Uuid::now_v7(),"look":{"dosi":dosi}});
    let setup =
        |change: Value| json!({"type":"dosi.setup","requestId":Uuid::now_v7(),"change":change});
    let before = caller.answer_call(read(false)).await;
    assert_eq!(before["type"], "command.result", "{before}");
    assert!(before["agents"].get("dosi").is_none());
    let saved = caller
        .answer_call(setup(json!({
            "type":"pick","agent":"codex","model":"gpt-6.3-astra","effort":"high"
        })))
        .await;
    assert_eq!(saved["type"], "command.done", "{saved}");
    let mut follow = read(true);
    follow["after"] = before["agents"]["revision"].clone();
    let answer = caller.answer_call(follow).await;
    let agents = &answer["agents"];
    assert_eq!(
        agents["choice"]["picks"],
        before["agents"]["choice"]["picks"]
    );
    let codex = agents["dosi"]["picks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pick| pick["agent"] == "codex")
        .unwrap();
    assert_eq!(codex["model"], "gpt-6.3-astra");
    assert_eq!(codex["effort"], "high");
    for change in [
        json!({"type":"tab","agent":"cursor"}),
        json!({"type":"view","chat":true}),
        json!({"type":"pick","agent":"codex","model":"bad\nname"}),
    ] {
        let answer = caller.answer_call(setup(change)).await;
        assert_eq!(answer["type"], "command.error", "{answer}");
    }
    let answer = caller
        .answer_call(json!({
            "type":"dosi.file.read","requestId":Uuid::now_v7(),"file":"memory"
        }))
        .await;
    assert_eq!(answer["type"], "command.error", "{answer}");
    runtime.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_device_can_list_folders_for_a_new_terminal() {
    let runtime = TestRuntime::new().await;
    runtime.create().await;
    let caller = runtime.handle.command_client(Origin::Device);
    let asked = Uuid::now_v7().to_string();
    let answer = caller
        .answer_call(json!({"type":"folders.list","requestId":asked}))
        .await;
    assert_eq!(answer["type"], "command.result", "{answer}");
    assert_eq!(answer["requestId"], asked.as_str());
    assert!(answer["folders"]["folders"].is_array());
    let home = &answer["folders"]["home"];
    assert_eq!(answer["folders"]["recent"], json!([home]));
    let opened = caller
        .answer_call(json!({"type":"folders.list","requestId":Uuid::now_v7(),"path":home}))
        .await;
    assert_eq!(&opened["folders"]["path"], home);
    assert_eq!(opened["folders"]["recent"], json!([]));
    for request in [
        json!({"type":"session.list","requestId":asked}),
        json!({"type":"folders.list","requestId":asked,"later":true}),
    ] {
        let answer = caller.answer_call(request).await;
        assert_eq!(
            (answer["type"].as_str(), answer["requestId"].as_str()),
            (Some("command.error"), Some(asked.as_str()))
        );
    }
    drop(caller);
    runtime.shutdown().await;
    drop(runtime);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_folder_survives_restart_and_is_private_to_the_account() {
    async fn request(
        runtime: &mut Runtime,
        project: Uuid,
        path: Option<&Path>,
        clear: bool,
    ) -> Value {
        let command: Command = serde_json::from_value(json!({
            "type":"folders.project","requestId":Uuid::now_v7(),"projectId":project,"path":path,"clear":clear
        }))
        .unwrap();
        command.validate().unwrap();
        assert!(command.runs_on_other_computers());
        let device = joined(runtime, Origin::Device);
        runtime
            .clients
            .expect_answer(command.request_id(), &device)
            .unwrap();
        let mut events = runtime.clients.listen();
        runtime.apply(&command).unwrap();
        while events.is_empty() {
            complete_next_job(runtime).await;
        }
        let heard = heard_by(&mut events);
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].0, Some(device.id));
        heard.into_iter().next().unwrap().1
    }

    let (mut runtime, storage) = registry_fixture();
    let project = Uuid::now_v7();
    let folder = storage.path().canonicalize().unwrap();
    let other = folder.join("other");
    std::fs::create_dir(&other).unwrap();
    sign_in(&mut runtime, false);
    assert_eq!(
        request(&mut runtime, project, Some(&folder), false).await["path"],
        json!(folder)
    );
    let gone = folder.join("missing");
    assert_eq!(
        request(&mut runtime, project, Some(&gone), false).await["type"],
        "command.error"
    );
    runtime.projects_listed(&BTreeSet::new());
    drop(runtime);

    let mut runtime = runtime_in(storage.path());
    runtime.scope.user = Some("another".to_owned());
    assert_eq!(
        request(&mut runtime, project, None, false).await["path"],
        Value::Null
    );
    sign_in(&mut runtime, false);
    runtime.here.config.initial_shell = Some(SHELL.to_owned());
    for (picked, expected) in [(Some(&other), &other), (None, &folder)] {
        let start: Command = serde_json::from_value(json!({
            "type":"session.create","requestId":Uuid::now_v7(),"projectId":project,"workingDir":picked
        })).unwrap();
        let id = runtime
            .begin_creation(start.clone(), None, creation::Restored::default())
            .unwrap();
        assert!(
            matches!(&runtime.here.creating[&id], Command::CreateSession { working_dir, .. } if working_dir.as_deref() == expected.to_str())
        );
        while runtime.here.creating.contains_key(&id) {
            complete_next_job(&mut runtime).await;
        }
        let session = &runtime.here.local[&id];
        assert_eq!(session.creation, start);
        assert_eq!(session.record.directory.as_deref(), expected.to_str());
        session.terminal.close().await.unwrap();
    }
    assert_eq!(
        request(&mut runtime, project, None, false).await["path"],
        json!(folder)
    );
    runtime.projects_listed(&BTreeSet::new());
    assert_eq!(
        request(&mut runtime, project, None, false).await["path"],
        Value::Null
    );
    assert_eq!(
        request(&mut runtime, project, Some(&other), false).await["path"],
        json!(other)
    );
    assert_eq!(
        request(&mut runtime, project, None, true).await["type"],
        "command.result"
    );
    assert_eq!(
        request(&mut runtime, project, None, false).await["path"],
        Value::Null
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_browser_uses_the_owners_sign_ins_only_while_the_session_is_private() {
    let (mut runtime, storage) = registry_fixture();
    let (id, terminal, project) = shared_agent(&mut runtime, storage.path()).await;
    let incarnation = terminal.incarnation_id;
    let generation = runtime.network.generation();
    let scope = runtime.scope.clone();
    let shared = terminal.canvas.desktop.sharing();
    for project_id in [None, Some(project)] {
        let joins = project_id.is_some();
        let command = Command::AttachSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: id.to_string(),
            expected_runtime_incarnation_id: incarnation.to_string(),
            project_id: project_id.clone(),
            expected_project_id: runtime.here.local[&id].access.project.clone(),
            expected_user_ids: vec![],
        };
        assert!(runtime.publications.administer(id));
        runtime.sharing_changed(SessionSharing {
            session: id,
            incarnation,
            shared_with: vec![],
            project: project_id
                .as_ref()
                .map(|project| Uuid::parse_str(project).unwrap()),
            project_sequence: 1,
        });
        let reply = BackendReply {
            generation,
            user_id: runtime.network.identity().map(|identity| identity.user_id),
            answer: crate::network::Answered::Done,
        };
        runtime.network_completed(&scope, &command, true, generation, Ok(reply));
        assert_eq!(runtime.here.local[&id].access.project, project_id);
        assert_eq!(*shared.borrow(), joins);
    }
    runtime.published(id, incarnation, Err(refused_by_server()));
    assert!(!*shared.borrow());
    terminal.close().await.unwrap();
}

#[cfg(unix)]
fn refused_by_server() -> crate::network::Error {
    crate::network::Error::Backend {
        status: 403,
        message: crate::text::Text::plain("gone"),
        limit: None,
    }
}

#[cfg(unix)]
pub(super) fn listed_session(fields: Value) -> SessionEntry {
    let mut entry = json!({
        "id": Uuid::nil(), "incarnationId": Uuid::nil(), "kind": "local", "name": "Build",
        "isOwner": true, "status": "running", "connectionState": "local", "prompt": false,
        "needsYou": false, "working": false, "sharedWith": [], "attention": false,
        "unread": false, "connectedUsers": [], "hidden": false, "look": "dark",
        "shownFace": "terminal",
    });
    if let (Some(entry), Value::Object(fields)) = (entry.as_object_mut(), fields) {
        entry.extend(fields);
    }
    serde_json::from_value(entry).unwrap()
}

/// A session with this shell, as this computer keeps it.
#[cfg(unix)]
async fn session_here(
    runtime: &mut Runtime,
    arguments: &[&str],
    folder: &Path,
    fields: Value,
) -> (Uuid, TerminalSession) {
    let (mut new, _) = NewSession::of(SHELL, arguments, folder);
    new.changes = runtime.changes.clone();
    let id = new.id;
    let terminal = TerminalSession::spawn(new).await.unwrap();
    let entry = listed_session(fields);
    let local = Local {
        terminal: terminal.clone(),
        record: crate::terminal::TerminalMetadata::default(),
        prompt: false,
        name: entry.name,
        access: local::Access {
            project: entry.project_id,
            project_sequence: 0,
            people: entry.shared_with,
        },
        joined: None,
        program: local::Program::default(),
        closing: false,
        restored_from: entry.restored_from.map(|id| Earlier {
            id: Uuid::parse_str(&id).unwrap(),
            run: Uuid::now_v7(),
        }),
        creation: Command::ListSessions {
            request_id: Uuid::now_v7().to_string(),
        },
        published: true,
        branch: None,
        wanted: None,
        conversation: restore::Conversation::default(),
        shared: watch::Sender::default(),
        files: (Uuid::now_v7(), PathBuf::new()),
    };
    runtime.here.local.insert(id, local);
    (id, terminal)
}

#[cfg(unix)]
async fn shared_agent(runtime: &mut Runtime, storage: &Path) -> (Uuid, TerminalSession, String) {
    let working = "printf '\\033]7501;state=working:app=claude-code\\007'; exec /bin/cat";
    let project = Uuid::now_v7().to_string();
    let fields = json!({"sharedWith": ["ana"], "projectId": project, "projectName": "Launch"});
    let (id, terminal) = session_here(runtime, &["-c", working], storage, fields).await;
    let local = runtime.here.local.get_mut(&id).unwrap();
    local.record.program = Some("claude".to_owned());
    (id, terminal, project)
}
