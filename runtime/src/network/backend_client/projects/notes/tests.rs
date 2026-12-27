use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, MutexGuard},
};

use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::super::{Lookups, project_key_proof};
use super::*;
use crate::{
    identity::{keys::DeviceKeys, pins::IdentityBundle},
    network::{
        BackendConfig,
        backend_client::tests::heard,
        fake_backend::{admits, client, serve_with},
    },
    projects::crypto::tests::person_with,
};

pub(crate) struct NotesServer {
    address: String,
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
                "hasMore": more, "historyTrimmed": false, "clearedPosition": 0, "lastMessagePurgeSequence": 0, "items": items}),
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
        if let Some(answer) = admits(&format!("{method} {path}")) {
            return answer;
        }
        match (method, parts.as_slice()) {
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
                let hidden = |name: &str| {
                    self.project
                        .filter(|_| self.made.last().is_some_and(|body| body[name] == true))
                };
                (
                    200,
                    json!({"projects": [{"id": person.listed, "name": "Launch", "ownerUserId": user}],
                    "invitations": [], "dosi": hidden("dosi"), "notes": hidden("notes"),
                    "speech": hidden("speech")}),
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
        Self::for_user(Uuid::now_v7()).await
    }

    async fn for_user(user: Uuid) -> Self {
        let (keys, identity) = person_with(user.to_string(), None);
        let kept = Arc::new(Kept {
            keys: Arc::new(keys),
            identity,
            listed: Uuid::now_v7(),
            state: Mutex::default(),
        });
        let server = Arc::clone(&kept);
        let address = serve_with(move |request| {
            let (method, target) = request.line.split_once(' ').unwrap();
            let (path, query) = target.split_once('?').unwrap_or((target, ""));
            let mut state = server.state();
            let before = state.sequence;
            let answer = state.answer(&server, method, path, query, &request.body);
            let wrote = state.sequence != before;
            (
                answer,
                wrote.then(|| state.hold_write_reply.take()).flatten(),
            )
        })
        .await;
        Self { address, kept }
    }

    pub(crate) async fn device(&self) -> (tempfile::TempDir, BackendClient) {
        let (root, network) = self.device_without_account();
        self.sign_in(&network).await;
        (root, network)
    }

    pub(crate) fn device_without_account(&self) -> (tempfile::TempDir, BackendClient) {
        client(&self.address)
    }

    pub(crate) async fn sign_in(&self, network: &BackendClient) {
        let identity = &self.kept.identity;
        network
            .verify_bundle(identity, Some(identity.root().unwrap()))
            .await
            .unwrap();
        let credentials = network.sign_in_as(&identity.user_id, Arc::clone(&self.kept.keys));
        let account = &credentials.account;
        *account.projects.lock().await = ProjectCache::for_device(&credentials);
        account.state().settled = true;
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
async fn dosi_rejects_an_old_identity_and_rechecks_the_project_on_retry() {
    let before = NotesServer::start().await;
    let user = before.user();
    let (_old, original) = before.device().await;
    original.dosi_read(user, 0).await.unwrap();
    let old_project = before.kept.state().project.unwrap();

    let server = NotesServer::for_user(user).await;
    *server.kept.state() = std::mem::take(&mut *before.kept.state());
    let (_new, device) = server.device().await;
    let returning = BackendClient::new(BackendConfig {
        data_root: original.inner.config.data_root.clone(),
        ..device.inner.config.clone()
    })
    .unwrap();
    server.sign_in(&returning).await;
    let credentials = device.credentials().unwrap();
    for client in [&device, &returning] {
        let Err(error) = client.dosi_read(user, 0).await else {
            panic!("Dosi trusted the first keys of the previous identity");
        };
        assert!(matches!(error, Error::Trust(_)), "{error}");
    }
    assert_eq!(
        device.pinned_hidden(&credentials, Hidden::Dosi).unwrap(),
        None
    );
    assert_eq!(server.made(), 1);

    server.lose_the_project();
    let log = device.dosi_read(user, 0).await.unwrap();
    assert!(log.devices.contains(&credentials.keys.device_id));
    let current = device
        .pinned_hidden(&credentials, Hidden::Dosi)
        .unwrap()
        .unwrap();
    assert_ne!(current, old_project);
    assert_eq!(server.kept.state().project, Some(current));
    returning.dosi_read(user, 0).await.unwrap();
    assert_eq!(
        returning.pinned_hidden(&credentials, Hidden::Dosi).unwrap(),
        Some(current)
    );
    assert_eq!(server.made(), 2);
}

#[tokio::test]
async fn speech_is_not_a_note_and_removed_keys_cannot_be_replayed() {
    use crate::speech::{ProjectKey, Region, Settings};
    let server = NotesServer::start().await;
    let (_one, first) = server.device().await;
    let (_two, second) = server.device().await;
    let user = server.user();
    let settings = Settings {
        enabled: true,
        key: Some(ProjectKey("not-a-real-speech-credential".into())),
        region: Region::Eu,
        voice: "Emma".into(),
    };
    first.speech_save(user, 0, &settings).await.unwrap();
    let old = server.kept.state().items[0].clone();
    let envelope = BASE64.decode(old["body"].as_str().unwrap()).unwrap();
    assert!(
        !String::from_utf8(envelope)
            .unwrap()
            .contains("not-a-real-speech-credential")
    );
    let listed = second.project_list().await.unwrap().ids();
    let credentials = second.credentials().unwrap();
    let project = server.kept.state().project.unwrap();
    assert!(!listed.contains(&project), "no app lists it");
    second
        .refresh_project(&credentials, project, None, Some(&mut Lookups::default()))
        .await
        .unwrap();
    assert_eq!(
        second.speech_read(user).await.unwrap(),
        (1, settings.clone())
    );
    assert!(second.speech_read(Uuid::now_v7()).await.is_err());
    server.fill(true);
    assert!(
        first
            .speech_save(user, 1, &Settings::default())
            .await
            .is_err()
    );
    assert!(!first.speech_read(user).await.unwrap().1.enabled);
    assert!(second.speech_read(user).await.unwrap().1.enabled);
    server.fill(false);
    second
        .speech_save(user, 1, &Settings::default())
        .await
        .unwrap();
    assert!(first.speech_save(user, 1, &settings).await.is_err());
    assert_eq!(
        first.speech_read(user).await.unwrap(),
        (2, Settings::default())
    );
    server.kept.state().items[0] = old;
    assert!(first.speech_read(user).await.is_err());
}

#[tokio::test]
async fn speech_read_verifies_signatures_after_recovery_and_survives_epoch_rotation() {
    use crate::speech::{ProjectKey, Region, Settings};
    let server = NotesServer::start().await;
    let (_one, first) = server.device().await;
    let user = server.user();
    let settings = Settings {
        enabled: true,
        key: Some(ProjectKey("not-a-real-speech-credential".into())),
        region: Region::Us,
        voice: "Emma".into(),
    };
    first.speech_save(user, 0, &settings).await.unwrap();
    let project = server.kept.state().project.unwrap();
    let original_item = server.kept.state().items[0].clone();

    // Simulate sole-owner recovery at epoch 2 (previous_key: None) followed by
    // a normal epoch rotation at epoch 3 (previous_key: Some(...)) where epoch 1's key is gone.
    let (_two, second) = server.device().await;
    drop(second.project_list().await.unwrap());
    let credentials = second.credentials().unwrap();
    second
        .refresh_project(&credentials, project, None, Some(&mut Lookups::default()))
        .await
        .unwrap();
    {
        let mut cache = credentials.projects().await.unwrap();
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
    assert!(second.speech_read(user).await.is_err());

    // Validly signed epoch-1 item still resolves to Settings::default() even after epoch 3 rotation.
    server.kept.state().items[0] = original_item;
    assert_eq!(
        second.speech_read(user).await.unwrap(),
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
    let listed = first.project_list().await.unwrap().event();
    let crate::network::NetworkEvent::Projects {
        list: crate::EventBody::ProjectsSnapshot { projects, .. },
        ..
    } = listed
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
    let mut events = first.events();
    first
        .refresh_project(
            &credentials,
            made.project,
            Some(7),
            Some(&mut Lookups::default()),
        )
        .await
        .unwrap();
    assert!(matches!(
        heard(&mut events)[..],
        [crate::network::NetworkEvent::Notes(Some(7))]
    ));
    let refreshed = BackendClient::projects_to_refresh(&credentials, BTreeSet::new(), None).await;
    assert!(refreshed.contains(&made.project));
    let shown = credentials.projects().await.unwrap().show(made.project);
    assert!(shown.is_err());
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
