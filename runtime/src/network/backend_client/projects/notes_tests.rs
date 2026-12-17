use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, MutexGuard, atomic::Ordering},
};

use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::super::{Lookups, project_key_proof};
use super::*;
use crate::{
    identity::{keys::DeviceKeys, pins::IdentityBundle},
    network::BackendConfig,
    projects::crypto_tests::person,
};

pub(crate) struct NotesServer {
    address: std::net::SocketAddr,
    kept: Arc<Kept>,
}

struct Kept {
    keys: Arc<DeviceKeys>,
    identity: IdentityBundle,
    listed: Uuid,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    project: Option<Uuid>,
    made: Vec<Value>,
    key_states: Vec<Value>,
    items: Vec<Value>,
    sequence: u64,
    hold_write_reply: Option<oneshot::Receiver<()>>,
    conflicts: usize,
    full: bool,
    refused_as_full: usize,
    unapproved: bool,
}

fn number(query: &str, name: &str) -> Option<u64> {
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
        .and_then(|value| value.parse().ok())
}

fn written(body: &[u8]) -> (Value, Value) {
    let written: Value = serde_json::from_slice(body).unwrap();
    let signed = BASE64.decode(written["body"].as_str().unwrap()).unwrap();
    (serde_json::from_slice(&signed).unwrap(), written)
}

impl State {
    fn made(&mut self, body: &[u8]) -> (u16, Value) {
        let made: Value = serde_json::from_slice(body).unwrap();
        self.made.push(made.clone());
        if self.project.is_some() {
            return (409, json!({"error": "Your notes already exist."}));
        }
        self.project = Uuid::parse_str(made["id"].as_str().unwrap()).ok();
        (204, Value::Null)
    }

    fn keys_put(&mut self, body: &[u8]) -> (u16, Value) {
        let (signed, written) = written(body);
        if signed["version"] != self.key_states.len() + 1 {
            return (
                409,
                json!({"error": "Project keys changed; refresh before retrying."}),
            );
        }
        self.key_states.push(json!({"version": signed["version"],
            "body": written["body"], "signature": written["signature"]}));
        (204, Value::Null)
    }

    fn page(&self, query: &str) -> (u16, Value) {
        let after = number(query, "after").unwrap();
        let limit = usize::try_from(number(query, "limit").unwrap()).unwrap();
        let mut items: Vec<Value> = self
            .items
            .iter()
            .filter(|item| item["sequence"].as_u64().unwrap() > after)
            .cloned()
            .collect();
        items.sort_by_key(|item| item["sequence"].as_u64());
        let more = items.len() > limit;
        items.truncate(limit);
        (
            200,
            json!({"sequence": self.sequence, "keyVersion": self.key_states.len(),
                "hasMore": more, "historyTrimmed": false, "clearedPosition": 0, "items": items}),
        )
    }

    fn put(&mut self, user: &str, id: &str, body: &[u8]) -> (u16, Value) {
        let (signed, written) = written(body);
        if signed["kind"] != "task" {
            return (
                400,
                json!({"error": "Messages and repositories do not go into your notes."}),
            );
        }
        let place = self.items.iter().position(|item| item["id"] == id);
        let version = place.map_or(0, |place| self.items[place]["version"].as_u64().unwrap());
        if written["expectedVersion"] != version {
            self.conflicts += 1;
            return (
                409,
                json!({"error": "This project item changed; refresh before retrying."}),
            );
        }
        if self.unapproved {
            return (
                403,
                json!({"error": "Approve this device before you use shared sessions."}),
            );
        }
        if self.full {
            self.refused_as_full += 1;
            return (
                403,
                json!({"error": "This project is full, because its tasks and repositories use all of its space. Make a new project to continue.",
                    "limit": "project-data", "most": 33_554_432}),
            );
        }
        self.sequence += 1;
        let item = json!({"id": id, "kind": "task", "version": signed["version"],
            "sequence": self.sequence, "position": self.sequence,
            "keyVersion": signed["keyVersion"], "userId": user, "deviceId": signed["deviceId"],
            "createdAt": "now", "body": written["body"], "signature": written["signature"]});
        match place {
            Some(place) => self.items[place] = item.clone(),
            None => self.items.push(item.clone()),
        }
        (200, item)
    }

    fn answer(
        &mut self,
        person: &Kept,
        method: &str,
        path: &str,
        query: &str,
        body: &[u8],
    ) -> (u16, Value) {
        let user = &person.identity.user_id;
        let keys = &person.keys;
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if let ["api", "projects", id, ..] = parts.as_slice()
            && self.project.map(|project| project.to_string()).as_deref() != Some(*id)
        {
            return (404, json!({"error": "Not found."}));
        }
        match (method, parts.as_slice()) {
            ("GET", ["health", "ready"]) => (200, crate::network::http::current_versions()),
            ("POST", ["api", "me", "devices", "challenge"]) => (
                200,
                json!({"challengeId": Uuid::now_v7(), "challengeBytes": BASE64.encode([7; 32])}),
            ),
            ("POST", ["api", "me", "device-sessions"]) => (200, json!({"session": "session"})),
            ("GET", ["api", "me", "identity"] | ["api", "users", _, "identity"]) => {
                (200, serde_json::to_value(&person.identity).unwrap())
            }
            ("GET", ["api", "users", _, "project-keys"]) => {
                let proof =
                    project_key_proof(user, &keys.device_id, keys.project_public()).unwrap();
                let signature = crypto::sign(keys.signing_key(), &proof).unwrap();
                (
                    200,
                    json!([{"userId": user, "deviceId": keys.device_id,
                        "publicKey": BASE64.encode(keys.project_public()),
                        "signature": BASE64.encode(signature)}]),
                )
            }
            ("GET", ["api", "projects"]) => {
                let speech = self.made.first().is_some_and(|body| body["speech"] == true);
                (
                    200,
                    json!({"projects": [{"id": person.listed, "name": "Launch", "ownerUserId": user}],
                    "invitations": [], "dosi": null, "notes": self.project.filter(|_| !speech),
                    "speech":self.project.filter(|_| speech)}),
                )
            }
            ("POST", ["api", "projects"]) => self.made(body),
            ("GET", ["api", "projects", id]) => (
                200,
                json!({"project": {"id": id, "name": "Notes", "ownerUserId": user},
                    "members": [{"userId": user, "handle": "you"}]}),
            ),
            ("GET", ["api", "projects", _, "keys"]) => {
                let after = usize::try_from(number(query, "afterVersion").unwrap()).unwrap();
                (
                    200,
                    json!({"ownerUserId": user, "members": [user],
                        "version": self.key_states.len(), "states": self.key_states[after..]}),
                )
            }
            ("PUT", ["api", "projects", _, "keys"]) => self.keys_put(body),
            ("GET", ["api", "projects", _, "content"]) => self.page(query),
            ("PUT", ["api", "projects", _, "content", id]) => self.put(user, id, body),
            _ => (
                400,
                json!({"error": "The test server has no such address."}),
            ),
        }
    }
}

impl Kept {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

impl NotesServer {
    pub(crate) async fn start() -> Self {
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
        let (keys, identity) = person();
        let kept = Arc::new(Kept {
            keys: Arc::new(keys),
            identity,
            listed: Uuid::now_v7(),
            state: Mutex::default(),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = Arc::clone(&kept);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let server = Arc::clone(&server);
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    let mut head = String::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                            return;
                        }
                        head.push_str(&line);
                        if line == "\r\n" {
                            break;
                        }
                    }
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length: ")
                                .and_then(|value| value.parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).await.unwrap();
                    let mut line = head.lines().next().unwrap().split(' ');
                    let (method, target) = (line.next().unwrap(), line.next().unwrap());
                    let (path, query) = target.split_once('?').unwrap_or((target, ""));
                    let (status, answer, hold) = {
                        let mut state = server.state();
                        let before = state.sequence;
                        let (status, answer) = state.answer(&server, method, path, query, &body);
                        let hold = if state.sequence != before {
                            state.hold_write_reply.take()
                        } else {
                            None
                        };
                        (status, answer, hold)
                    };
                    if let Some(hold) = hold {
                        drop(hold.await);
                    }
                    let answer = if answer.is_null() {
                        String::new()
                    } else {
                        answer.to_string()
                    };
                    let response = format!(
                        "HTTP/1.1 {status} Reply\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                        answer.len()
                    );
                    drop(reader.get_mut().write_all(response.as_bytes()).await);
                });
            }
        });
        Self { address, kept }
    }

    pub(crate) async fn device(&self) -> (tempfile::TempDir, BackendClient) {
        let (root, network) = self.device_without_account();
        self.sign_in(&network).await;
        (root, network)
    }

    pub(crate) fn device_without_account(&self) -> (tempfile::TempDir, BackendClient) {
        let root = tempfile::tempdir().unwrap();
        let network = BackendClient::new(BackendConfig {
            api_url: format!("http://{}/", self.address).parse().unwrap(),
            issuer: format!("http://{}", self.address),
            client_id: "test".into(),
            scopes: vec![],
            data_root: kodosi_os::fs::canonicalize(root.path()).unwrap(),
            secret_service: "test".into(),
            isolated: true,
        })
        .unwrap();
        (root, network)
    }

    pub(crate) async fn sign_in(&self, network: &BackendClient) {
        let identity = &self.kept.identity;
        network
            .verify_bundle(identity, Some(identity.root().unwrap()))
            .await
            .unwrap();
        let credentials = Credentials {
            user_id: identity.user_id.clone(),
            display_name: "You".to_owned(),
            token: Zeroizing::new("token".into()),
            keys: Arc::clone(&self.kept.keys),
            enrolled: true,
            notice: None,
            generation: network.generation(),
            cancel: CancellationToken::new(),
        };
        *network.inner.projects.lock().await = ProjectCache {
            generation: credentials.generation,
            registered: Some(credentials.keys.device_id.clone()),
            ..ProjectCache::default()
        };
        *network.inner.credentials.write().unwrap() = Some(credentials);
        network
            .inner
            .identity_settled
            .store(true, Ordering::Release);
    }

    pub(crate) fn user(&self) -> Uuid {
        Uuid::parse_str(&self.kept.identity.user_id).unwrap()
    }

    pub(crate) fn versions(&self) -> Vec<u64> {
        let state = self.kept.state();
        state
            .items
            .iter()
            .map(|item| item["version"].as_u64().unwrap())
            .collect()
    }

    pub(crate) fn hold_next_write_reply(&self) -> oneshot::Sender<()> {
        let (release, hold) = oneshot::channel();
        self.kept.state().hold_write_reply = Some(hold);
        release
    }

    pub(crate) fn made(&self) -> usize {
        self.kept.state().made.len()
    }

    pub(crate) fn conflicts(&self) -> usize {
        self.kept.state().conflicts
    }

    pub(crate) fn fill(&self, full: bool) {
        self.kept.state().full = full;
    }

    pub(crate) fn refused_as_full(&self) -> usize {
        self.kept.state().refused_as_full
    }

    fn unapprove(&self, unapproved: bool) {
        self.kept.state().unapproved = unapproved;
    }

    pub(crate) fn lose_the_notes(&self) {
        let mut state = self.kept.state();
        state.items.clear();
        state.sequence = 0;
    }

    pub(crate) fn lose_the_project(&self) {
        let mut state = self.kept.state();
        *state = State {
            made: std::mem::take(&mut state.made),
            ..State::default()
        };
    }
}

#[tokio::test]
async fn speech_is_not_a_note_and_removed_keys_cannot_be_replayed() {
    use crate::speech::{ProjectKey, Region, Settings};
    let server = NotesServer::start().await;
    let (_one, first) = server.device().await;
    let (_two, second) = server.device().await;
    let user = server.user().to_string();
    let settings = Settings {
        enabled: true,
        key: Some(ProjectKey("not-a-real-speech-credential".into())),
        region: Region::Eu,
        voice: "Emma".into(),
    };
    first.speech_save(&user, 0, &settings).await.unwrap();
    let old = server.kept.state().items[0].clone();
    let envelope = BASE64.decode(old["body"].as_str().unwrap()).unwrap();
    assert!(
        !String::from_utf8(envelope)
            .unwrap()
            .contains("not-a-real-speech-credential")
    );
    let listed = second.project_list().await.unwrap();
    assert!(listed.get("speech").is_none());
    let credentials = second.credentials().unwrap();
    let project = server.kept.state().project.unwrap();
    second
        .refresh_project(&credentials, project, None, true, &mut Lookups::default())
        .await
        .unwrap();
    assert_eq!(
        second.speech_read(&user).await.unwrap(),
        (1, settings.clone())
    );
    assert!(
        second
            .speech_read(&Uuid::now_v7().to_string())
            .await
            .is_err()
    );
    server.fill(true);
    assert!(
        first
            .speech_save(&user, 1, &Settings::default())
            .await
            .is_err()
    );
    assert!(!first.speech_read(&user).await.unwrap().1.enabled);
    assert!(second.speech_read(&user).await.unwrap().1.enabled);
    server.fill(false);
    second
        .speech_save(&user, 1, &Settings::default())
        .await
        .unwrap();
    assert!(first.speech_save(&user, 1, &settings).await.is_err());
    assert_eq!(
        first.speech_read(&user).await.unwrap(),
        (2, Settings::default())
    );
    server.kept.state().items[0] = old;
    assert!(first.speech_read(&user).await.is_err());
}

#[tokio::test]
async fn speech_read_verifies_signatures_after_recovery_and_survives_epoch_rotation() {
    use crate::speech::{ProjectKey, Region, Settings};
    let server = NotesServer::start().await;
    let (_one, first) = server.device().await;
    let user = server.user().to_string();
    let settings = Settings {
        enabled: true,
        key: Some(ProjectKey("not-a-real-speech-credential".into())),
        region: Region::Us,
        voice: "Emma".into(),
    };
    first.speech_save(&user, 0, &settings).await.unwrap();
    let project = server.kept.state().project.unwrap();
    let original_item = server.kept.state().items[0].clone();

    // Simulate sole-owner recovery at epoch 2 (previous_key: None) followed by
    // a normal epoch rotation at epoch 3 (previous_key: Some(...)) where epoch 1's key is gone.
    let (_two, second) = server.device().await;
    drop(second.project_list().await.unwrap());
    let credentials = second.credentials().unwrap();
    second
        .refresh_project(&credentials, project, None, true, &mut Lookups::default())
        .await
        .unwrap();
    {
        let mut cache = second.inner.projects.lock().await;
        let cached = cache.projects.get_mut(&project).unwrap();
        let first_state = cached.states.get(&1).unwrap().clone();
        let mut recovered = first_state.state.clone();
        recovered.version = 2;
        recovered.epoch = 2;
        recovered.previous_hash.clone_from(&first_state.hash);
        recovered.previous_key = None;
        let epoch2 = crate::projects::crypto::secret().unwrap();
        let epoch3 = crate::projects::crypto::secret().unwrap();
        let mut rotated = recovered.clone();
        rotated.version = 3;
        rotated.epoch = 3;
        rotated.previous_key =
            Some(crate::projects::crypto::seal_previous(project, 3, &epoch3, &epoch2).unwrap());
        cached.states.insert(
            2,
            crate::projects::crypto::VerifiedState {
                state: recovered,
                hash: "recovered".into(),
                identities: first_state.identities.clone(),
            },
        );
        cached.states.insert(
            3,
            crate::projects::crypto::VerifiedState {
                state: rotated,
                hash: "rotated".into(),
                identities: first_state.identities,
            },
        );
        cached.keys.remove(&1);
        cached.keys.insert(2, epoch2);
        cached.keys.insert(3, epoch3);
    }

    // Forged unsigned item referencing epoch 1 with inflated version must be rejected and NOT pinned.
    let mut forged = original_item.clone();
    forged["version"] = json!(99);
    forged["signature"] = json!(BASE64.encode([0u8; 3309]));
    server.kept.state().items[0] = forged;
    assert!(second.speech_read(&user).await.is_err());

    // Validly signed epoch-1 item still resolves to Settings::default() even after epoch 3 rotation.
    server.kept.state().items[0] = original_item;
    assert_eq!(
        second.speech_read(&user).await.unwrap(),
        (1, Settings::default())
    );
}

#[tokio::test]
async fn the_notes_project_is_made_once_and_no_app_lists_it() {
    let server = NotesServer::start().await;
    let (_first_root, first) = server.device().await;
    let (_second_root, second) = server.device().await;

    let made = first.notes_read(server.user(), None).await.unwrap();
    let found = second.notes_read(server.user(), None).await.unwrap();
    assert_eq!(found.project, made.project);
    assert_eq!(
        server.kept.state().made,
        [json!({"id": made.project, "name": "Notes", "notes": true})]
    );
    for device in [&first, &second] {
        let credentials = device.credentials().unwrap();
        assert_eq!(
            device.pinned_hidden(&credentials, Hidden::Notes).unwrap(),
            Some(made.project)
        );
    }

    let credentials = first.credentials().unwrap();
    let listed = first.project_list().await.unwrap();
    let Ok(crate::EventBody::ProjectsSnapshot { projects, .. }) = crate::EventBody::new(listed)
    else {
        panic!("the list of projects is not one that an app reads");
    };
    assert_eq!(
        projects
            .iter()
            .map(|project| project.name.as_str())
            .collect::<Vec<_>>(),
        ["Launch"]
    );
    let changed = first
        .refresh_project(
            &credentials,
            made.project,
            Some(7),
            true,
            &mut Lookups::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        changed,
        Some(json!({"type": "network.notes", "sequence": 7}))
    );
    let refreshed = first.projects_to_refresh(BTreeSet::new(), None).await;
    assert!(refreshed.contains(&made.project));
    assert!(
        first
            .show_project(&credentials, made.project)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn another_device_reads_a_merged_note_larger_than_one_edit() {
    let server = NotesServer::start().await;
    let (_first, writer) = server.device().await;
    let (_second, reader) = server.device().await;
    let me = server.user();
    let project = writer.notes_read(me, None).await.unwrap().project;
    let data = vec![0x51; 300 * 1024];
    let unit = "week:2026-11-23";
    assert!(matches!(
        writer
            .notes_write(me, project, unit, 0, &data)
            .await
            .unwrap(),
        NoteWrite::Taken(_)
    ));
    let page = reader.notes_read(me, None).await.unwrap();
    let [received] = page.units.as_slice() else {
        panic!("the other notebook did not receive the week");
    };
    assert_eq!(received.unit, unit);
    assert!(received.bytes == data);
}

#[tokio::test]
async fn encrypted_ink_and_its_page_reopen_together_on_another_device() {
    let server = NotesServer::start().await;
    let (first, writer) = server.device().await;
    let (second, reader) = server.device().await;
    let me = server.user();
    let project = writer.notes_read(me, None).await.unwrap().project;
    let mut source = ::notes::Notes::open(&first.path().join("paper")).unwrap();
    let open = r#"{"type":"open","view":"pen","today":"2026-12-15"}"#;
    let book: Value = serde_json::from_str(&source.frame(open).unwrap().frames[0]).unwrap();
    let points = [127, -98, 192].repeat(16_000);
    let mark = json!({"id":7,"width":4,"subunits":64,"points":points});
    let edit = json!({
        "type":"edit","view":"pen","epoch":book["epoch"],"leaf":"page:paper","seq":1,"base":1,
        "change":{"ink":{"page:":{"height":1000,"insert":[[0,mark]]}}}
    });
    assert!(source.frame(&edit.to_string()).unwrap().changed);
    while let Some(push) = source.push().unwrap() {
        assert!(matches!(
            writer
                .notes_write(me, project, &push.unit, push.expected, &push.bytes)
                .await
                .unwrap(),
            NoteWrite::Taken(_)
        ));
        source.pushed(push.expected + 1).unwrap();
    }
    let page = reader.notes_read(me, None).await.unwrap();
    assert!(page.units.iter().any(|unit| unit.unit.starts_with("ink:")));
    let mut destination = ::notes::Notes::open(&second.path().join("paper")).unwrap();
    for unit in page.units {
        destination
            .fetched(&unit.unit, unit.version, &unit.bytes)
            .unwrap();
    }
    let answer = destination
        .frame(r#"{"type":"getLeaf","view":"pen","leaf":"page:paper"}"#)
        .unwrap();
    let leaf: Value = serde_json::from_str(&answer.frames[0]).unwrap();
    assert_eq!(leaf["body"]["ink"]["page:"]["strokes"][0], mark);
}

#[tokio::test]
async fn a_write_is_full_only_when_the_server_says_that_the_notes_have_no_room() {
    let server = NotesServer::start().await;
    let (_root, device) = server.device().await;
    let me = server.user();
    let project = device.notes_read(me, None).await.unwrap().project;

    server.unapprove(true);
    assert!(matches!(
        device.notes_write(me, project, "pages", 0, b"[]").await,
        Err(Error::Backend { status: 403, .. })
    ));
    server.unapprove(false);
    server.fill(true);
    assert!(matches!(
        device.notes_write(me, project, "pages", 0, b"[]").await,
        Ok(NoteWrite::Full)
    ));
}

#[tokio::test]
async fn the_notebook_of_one_account_never_syncs_with_another_that_signed_in_since() {
    let server = NotesServer::start().await;
    let (_root, device) = server.device().await;
    let project = device
        .notes_read(server.user(), None)
        .await
        .unwrap()
        .project;

    let earlier = Uuid::now_v7();
    assert!(matches!(
        device.notes_read(earlier, None).await,
        Err(Error::Stale)
    ));
    assert!(matches!(
        device
            .notes_write(earlier, project, "pages", 0, b"[]")
            .await,
        Err(Error::Stale)
    ));
    assert_eq!(server.versions(), Vec::<u64>::new());
}

#[test]
fn a_unit_keeps_its_item() {
    let project = Uuid::parse_str("44444444-4444-4444-8444-444444444444").unwrap();
    assert_eq!(
        note_item(project, "week:2026-11-23").unwrap().to_string(),
        "54174185-75a7-8c29-a996-38d43556d7a0"
    );
}
