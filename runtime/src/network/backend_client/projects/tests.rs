use std::sync::atomic::AtomicU64;

use super::super::tests::{fixture, heard, signed_in_at};
use super::*;
#[cfg(feature = "host")]
use crate::dosi::{DosiFile, WorkspaceEdit, WorkspaceResult, WorkspaceWrite};
use crate::projects::{Action, Snapshot};
use crate::{
    Command, EventBody,
    hex::hex,
    identity::{
        friends::{Friend, FriendList},
        keys::DeviceKeys,
    },
    network::{NetworkEvent, backend_client::BackendClient, http::Credentials},
};
use crate::{
    limits::PROJECT_ITEM_BYTES,
    network::fake_backend::{Script, admits, client, serve},
    projects::crypto::tests::{after, first_state, judged, person, wrapped},
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[test]
fn received_content_requires_the_signed_identity_metadata_and_matching_project_key() {
    let (keys, identity) = person();
    let user = identity.user_id.clone();
    let (project, cached, key) = signed_project(&keys, &identity);
    let mut content = project_crypto::Content {
        project_id: project,
        id: Uuid::now_v7(),
        kind: "message".into(),
        version: 1,
        key_version: 1,
        epoch: 1,
        author_id: user.clone(),
        device_id: keys.device_id.clone(),
        nonce: String::new(),
        ciphertext: String::new(),
    };
    content
        .encrypt(
            &key,
            &serde_json::to_vec(&Payload::Message {
                text: "Ready for review".into(),
                author_name: "Alice".into(),
                agent: Some("Claude".into()),
                terminal_id: None,
            })
            .unwrap(),
        )
        .unwrap();
    let (body, signature) =
        project_crypto::sign(project_crypto::CONTENT_DOMAIN, &keys, &content).unwrap();
    let item = Item {
        id: content.id,
        kind: "message".into(),
        version: 1,
        sequence: 1,
        position: 1,
        key_version: 1,
        user_id: user,
        device_id: keys.device_id.clone(),
        created_at: "now".into(),
        body,
        signature,
    };
    assert!(
        matches!(cached.payload(project, &item, PROJECT_ITEM_BYTES).unwrap(),Payload::Message { text,.. } if text == "Ready for review")
    );
    assert!(
        cached
            .payload(Uuid::now_v7(), &item, PROJECT_ITEM_BYTES)
            .is_err()
    );
    let mut changed = item.clone();
    changed.version += 1;
    assert!(
        cached
            .payload(project, &changed, PROJECT_ITEM_BYTES)
            .is_err()
    );
    changed = item.clone();
    changed.signature = BASE64.encode(vec![0; 3309]);
    assert!(
        cached
            .payload(project, &changed, PROJECT_ITEM_BYTES)
            .is_err()
    );
    let mut missing = cached.clone();
    missing.keys.clear();
    assert!(missing.payload(project, &item, PROJECT_ITEM_BYTES).is_err());
    missing = cached.clone();
    missing.states.clear();
    assert!(missing.payload(project, &item, PROJECT_ITEM_BYTES).is_err());
    content.epoch = 2;
    (changed.body, changed.signature) =
        project_crypto::sign(project_crypto::CONTENT_DOMAIN, &keys, &content).unwrap();
    assert!(
        cached
            .payload(project, &changed, PROJECT_ITEM_BYTES)
            .is_err()
    );
}

#[tokio::test]
async fn a_device_with_new_keys_registers_its_own_project_key() {
    let (_root, network, credentials, fake) = dosi_project().await;
    network.register_project_key(&credentials).await.unwrap();
    assert!(fake.take_requests().is_empty());
    let replaced = network.sign_in_as(&credentials.user_id, DeviceKeys::generate().unwrap());
    assert!(matches!(
        network.writing_key(&replaced, fake.project).await,
        Err(Error::Stale)
    ));
    network.register_project_key(&replaced).await.unwrap();
    assert_eq!(fake.take_requests(), ["PUT /api/me/project-key"]);
    assert!(matches!(
        network.writing_key(&replaced, fake.project).await,
        Err(Error::ProjectKeysPending)
    ));
    assert!(matches!(
        network.register_project_key(&credentials).await,
        Err(Error::Stale)
    ));
}

fn signed_project(keys: &DeviceKeys, owner: &IdentityBundle) -> (Uuid, CachedProject, Secret) {
    let (state, key) = first_state(keys, owner, &[]);
    let first = judged(&state, keys, None).unwrap();
    (state.project_id, known([(first, &key)]), key)
}

/// A project of which this device knows these states, with the key of each epoch.
fn known<const N: usize>(states: [(VerifiedState, &Secret); N]) -> CachedProject {
    let mut cached = CachedProject::default();
    for (state, key) in states {
        cached.keys.insert(state.state.epoch, key.clone());
        cached.states.insert(state.state.version, state);
    }
    cached
}

/// What a device sends as the next state, as another device reads it from the server.
fn sent(state: &Value, previous: &VerifiedState) -> VerifiedState {
    let signed = SignedState {
        version: previous.state.version + 1,
        body: state["body"].as_str().unwrap().to_owned(),
        signature: state["signature"].as_str().unwrap().to_owned(),
    };
    let (project, owner) = (previous.state.project_id, &previous.state.owner_user_id);
    let anchor = previous.state.members[owner].root().unwrap();
    project_crypto::verify_state(&signed, project, owner, &anchor, Some(previous)).unwrap()
}

fn recipient_key(keys: &DeviceKeys, user: &str) -> RecipientKey {
    let proof = project_key_proof(user, &keys.device_id, keys.project_public()).unwrap();
    RecipientKey {
        user_id: user.to_owned(),
        device_id: keys.device_id.clone(),
        public_key: BASE64.encode(keys.project_public()),
        signature: BASE64.encode(crypto::sign(keys.signing_key(), &proof).unwrap()),
    }
}

#[tokio::test]
async fn a_key_made_by_someone_who_left_is_replaced_before_anyone_writes_with_it() {
    let (alice, alice_identity) = person();
    let alice = Arc::new(alice);
    let (bob, bob_identity) = person();
    let (owner, member) = (alice_identity.user_id.clone(), bob_identity.user_id.clone());
    let (first, first_key) = first_state(&alice, &alice_identity, &[&bob_identity]);
    let project = first.project_id;
    let first = judged(&first, &alice, None).unwrap();
    let departure = |author: &DeviceKeys, author_id: &str, key: &Secret| {
        let mut left = after(&first);
        left.epoch = 2;
        left.author_id = author_id.to_owned();
        left.device_id.clone_from(&author.device_id);
        left.members.remove(&member);
        left.previous_key =
            Some(project_crypto::seal_previous(project, 2, key, &first_key).unwrap());
        left.recipients = vec![wrapped(&left, &owner, &alice, key)];
        let left = judged(&left, author, Some(&first)).unwrap();
        known([(first.clone(), &first_key), (left, key)])
    };
    let (_root, network) = fixture();
    let credentials = device(&network, &owner, Arc::clone(&alice), []).await;
    let lookups = || Lookups {
        bundles: BTreeMap::from([(owner.clone(), alice_identity.clone())]),
        keys: BTreeMap::from([(owner.clone(), vec![recipient_key(&alice, &owner)])]),
    };

    let removed = departure(&alice, &owner, &project_crypto::secret().unwrap());
    assert!(!removed.key_maker_left());
    assert!(
        network
            .next_project_state(&credentials, project, &removed, None, None, &mut lookups())
            .await
            .unwrap()
            .is_none()
    );

    let bob_key = project_crypto::secret().unwrap();
    let mut left = departure(&bob, &member, &bob_key);
    assert!(left.key_maker_left());
    let mut cache = ProjectCache {
        projects: BTreeMap::from([(project, left.clone())]),
        ..ProjectCache::for_device(&credentials)
    };
    assert!(cache.writing_key(project).is_err());
    let body = network
        .next_project_state(&credentials, project, &left, None, None, &mut lookups())
        .await
        .unwrap()
        .expect("a new key");
    let rotated = sent(&body, &left.states[&2]);
    assert_eq!(
        (rotated.state.epoch, rotated.state.author_id.as_str()),
        (3, owner.as_str())
    );
    let new_key = project_crypto::unwrap(&rotated.state, &owner, &alice).unwrap();
    assert_ne!(new_key.as_ref(), bob_key.as_ref());
    assert_eq!(
        project_crypto::open_previous(&rotated.state, &new_key)
            .unwrap()
            .as_ref(),
        bob_key.as_ref()
    );
    left.states.insert(3, rotated);
    left.keys.insert(3, new_key.clone());
    assert!(!left.key_maker_left());
    cache.projects.insert(project, left);
    assert_eq!(
        cache.writing_key(project).unwrap().key.as_ref(),
        new_key.as_ref()
    );
}

#[tokio::test]
async fn a_device_keeps_the_project_state_that_it_signed_when_the_server_withholds_it() {
    let (alice, alice_identity) = person();
    let alice = Arc::new(alice);
    let (_, bob_identity) = person();
    let (owner, member) = (alice_identity.user_id.clone(), bob_identity.user_id.clone());
    let (first, key) = first_state(&alice, &alice_identity, &[&bob_identity]);
    let project = first.project_id;
    let first = judged(&first, &alice, None).unwrap();
    let next_key = project_crypto::secret().unwrap();
    let mut removed = after(&first);
    removed.epoch = 2;
    removed.members.remove(&member);
    removed.previous_key =
        Some(project_crypto::seal_previous(project, 2, &next_key, &key).unwrap());
    removed.recipients = vec![wrapped(&removed, &owner, &alice, &next_key)];
    let (body, signature) =
        project_crypto::sign(project_crypto::STATE_DOMAIN, &alice, &removed).unwrap();

    let (storage, network) = fixture();
    std::fs::create_dir_all(storage.path().join("network")).unwrap();
    let withheld = known([(first, &key)]);
    let projects = [(project, withheld.clone())];
    let credentials = device(&network, &owner, Arc::clone(&alice), projects).await;

    network
        .apply_own_state(
            &credentials,
            project,
            &json!({"body": body, "signature": signature}),
        )
        .await
        .unwrap();
    let kept = credentials.projects().await.unwrap().projects[&project]
        .states
        .last_key_value()
        .map(|(version, state)| (*version, state.state.members.contains_key(&member)));
    assert_eq!(kept, Some((2, false)));
    let restarted = BackendClient::new(network.inner.config.clone()).unwrap();
    *credentials.account.projects.lock().await = ProjectCache::for_device(&credentials);
    assert!(
        restarted
            .remember_project(&credentials, project, withheld)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_second_invitation_of_a_friend_leaves_the_project_readable() {
    let ((alice, alice_identity), (bob, bob_identity)) = (person(), person());
    let (owner, friend) = (alice_identity.user_id.clone(), bob_identity.user_id.clone());
    let (first, key) = first_state(&alice, &alice_identity, &[&bob_identity]);
    let project = first.project_id;
    let invited = known([(judged(&first, &alice, None).unwrap(), &key)]);
    let mut friends = FriendList::new(&owner);
    let bob_as_friend = Friend {
        handle: "bob".into(),
        root: Some(hex(&bob_identity.root().unwrap())),
        verified: true,
    };
    friends.friends.insert(friend.clone(), bob_as_friend);
    let on = identity::friends::Head::default();
    let (friends, _) = friends
        .sign(&on, &alice.device_id, alice.signing_key())
        .unwrap();
    let published = |keys: &DeviceKeys, identity: &IdentityBundle| {
        let key = recipient_key(keys, &identity.user_id);
        let key = json!([{"userId": key.user_id, "deviceId": key.device_id,
            "publicKey": key.public_key, "signature": key.signature}]);
        (serde_json::to_value(identity).unwrap(), key)
    };
    let people = [
        published(&alice, &alice_identity),
        published(&bob, &bob_identity),
    ];
    let history =
        json!({"ownerUserId": owner, "members": [owner, friend], "version": 1, "states": []});
    let other = friend.clone();
    let address = serve(move |request| {
        let (_, path) = request.line.split_once(' ').unwrap();
        let (identity, key) = &people[usize::from(path.contains(&other))];
        admits(&request.line).unwrap_or_else(|| {
            let answer = match path.rsplit('/').next().unwrap() {
                // The same answer as to a first invitation, but the server keeps nothing.
                "invitations" => &Value::Null,
                "identity" => identity,
                "project-keys" => key,
                _ => &history,
            };
            (200, answer.clone())
        })
    })
    .await;
    let (_storage, network) = client(&address);
    let credentials = device(&network, &owner, alice, [(project, invited)]).await;
    let mut kept = network.inner.kept.lock().await;
    kept.friend_lists.put(&owner, friends).unwrap();
    drop(kept);

    let invite = Command::InviteProject {
        request_id: Uuid::now_v7().to_string(),
        project_id: project.to_string(),
        user_id: friend,
    };
    network.change_project(&invite).await.unwrap();
    let read = network.project_keys(&credentials, project).await.unwrap();
    assert_eq!(read.version(), 1);
}

fn continued(keys: &DeviceKeys, cached: &CachedProject, created_at_ms: u64) -> CachedProject {
    let previous = cached.states.last_key_value().unwrap().1;
    let mut state = after(previous);
    state.created_at_ms = created_at_ms;
    let mut next = cached.clone();
    next.states
        .insert(state.version, judged(&state, keys, Some(previous)).unwrap());
    next
}

#[tokio::test]
async fn a_check_that_read_an_older_project_history_takes_the_newer_one_that_continues_it() {
    let (keys, identity) = person();
    let user = identity.user_id.clone();
    let (project, first, _) = signed_project(&keys, &identity);
    let second = continued(&keys, &first, 2000);
    let third = continued(&keys, &second, 2000);
    let fork = continued(&keys, &first, 2001);
    let (storage, network) = fixture();
    std::fs::create_dir_all(storage.path().join("network")).unwrap();
    let credentials = device(&network, &user, keys, []).await;
    network
        .remember_project(&credentials, project, third)
        .await
        .unwrap();
    let taken = network
        .remember_project(&credentials, project, second)
        .await
        .unwrap();
    assert_eq!(taken.states.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);
    assert!(
        network
            .remember_project(&credentials, project, fork)
            .await
            .is_err()
    );
}

/// A device of this person that knows these projects.
async fn device<const N: usize>(
    network: &BackendClient,
    user: &str,
    keys: impl Into<Arc<DeviceKeys>>,
    projects: [(Uuid, CachedProject); N],
) -> Credentials {
    let credentials = network.sign_in_as(user, keys);
    *credentials.account.projects.lock().await = ProjectCache {
        projects: projects.into(),
        ..ProjectCache::for_device(&credentials)
    };
    credentials
}

fn message(text: &str) -> Payload {
    Payload::Message {
        text: text.into(),
        author_name: "Alice".into(),
        agent: None,
        terminal_id: None,
    }
}

struct FakeProject {
    project: Uuid,
    key: Secret,
    keys: Arc<DeviceKeys>,
    user: String,
    items: std::sync::Mutex<Vec<Value>>,
    requests: std::sync::Mutex<Vec<String>>,
    refusals: std::sync::Mutex<std::collections::VecDeque<Value>>,
    trimmed: AtomicBool,
    cleared: AtomicU64,
    purge: AtomicU64,
    /// It takes the next item, and its answer gets lost.
    loses: AtomicBool,
}

impl FakeProject {
    fn new(project: Uuid, key: Secret, keys: Arc<DeviceKeys>, user: String) -> Self {
        Self {
            project,
            key,
            keys,
            user,
            items: std::sync::Mutex::default(),
            requests: std::sync::Mutex::default(),
            refusals: std::sync::Mutex::default(),
            trimmed: AtomicBool::default(),
            cleared: AtomicU64::default(),
            purge: AtomicU64::default(),
            loses: AtomicBool::default(),
        }
    }

    fn add(&self, id: Uuid, version: u64, payload: &Payload) -> u64 {
        let kind = payload.kind();
        let mut content = project_crypto::Content {
            project_id: self.project,
            id,
            kind: kind.into(),
            version,
            key_version: 1,
            epoch: 1,
            author_id: self.user.clone(),
            device_id: self.keys.device_id.clone(),
            nonce: String::new(),
            ciphertext: String::new(),
        };
        content
            .encrypt(&self.key, &serde_json::to_vec(payload).unwrap())
            .unwrap();
        let (body, signature) =
            project_crypto::sign(project_crypto::CONTENT_DOMAIN, &self.keys, &content).unwrap();
        self.store(id, kind, version, &body, &signature)["sequence"]
            .as_u64()
            .unwrap()
    }

    fn sequence(items: &[Value]) -> u64 {
        items
            .iter()
            .filter_map(|item| item["sequence"].as_u64())
            .max()
            .unwrap_or_default()
    }

    fn store(&self, id: Uuid, kind: &str, version: u64, body: &str, signature: &str) -> Value {
        let mut items = self.items.lock().unwrap();
        let sequence = Self::sequence(&items) + 1;
        let mut item = json!({"id":id,"kind":kind,"version":version,"sequence":sequence,"position":sequence,
            "keyVersion":1,"userId":self.user,"deviceId":self.keys.device_id,"createdAt":"now","body":body,
            "signature":signature});
        if let Some(index) = items.iter().position(|kept| kept["id"] == id.to_string()) {
            item["position"] = items.remove(index)["position"].clone();
        }
        items.push(item.clone());
        item
    }

    fn page(&self, query: &str) -> Value {
        let field = |name: &str| {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
        };
        let number = |name: &str| field(name).and_then(|value| value.parse::<u64>().ok());
        let items = self.items.lock().unwrap().clone();
        let cleared = self.cleared.load(Ordering::Relaxed);
        let order = if field("before").is_some() {
            "position"
        } else {
            "sequence"
        };
        let mut selected = items
            .iter()
            .filter(|item| field("kind").is_none_or(|kind| item["kind"] == kind))
            .filter(|item| {
                item["kind"] != "message" || item["position"].as_u64().unwrap() > cleared
            })
            .filter(|item| item["sequence"].as_u64().unwrap() > number("after").unwrap_or(0))
            .filter(|item| {
                number("before").is_none_or(|before| item["position"].as_u64().unwrap() < before)
            })
            .cloned()
            .collect::<Vec<_>>();
        selected.sort_by_key(|item| item[order].as_u64().unwrap());
        if field("before").is_some() {
            selected.reverse();
        }
        let limit = usize::try_from(number("limit").unwrap_or(100)).unwrap();
        let has_more = selected.len() > limit;
        selected.truncate(limit);
        selected.sort_by_key(|item| item[order].as_u64().unwrap());
        let trimmed = self.trimmed.load(Ordering::Relaxed);
        let purge = self.purge.load(Ordering::Relaxed);
        json!({"projectId":self.project,"sequence":Self::sequence(&items).max(purge),"keyVersion":1,"hasMore":has_more,
            "lastMessagePurgeSequence":purge,
            "historyTrimmed":trimmed,"clearedPosition":cleared,"items":selected})
    }

    fn answer(&self, line: &str, body: &[u8]) -> Value {
        let (method, target) = line.split_once(' ').unwrap();
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        self.requests.lock().unwrap().push(line.to_owned());
        if path == "/api/me/project-key" {
            return Value::Null;
        }
        if path.ends_with("/keys") {
            return json!({"ownerUserId":self.user,"members":[self.user],"version":1,"states":[]});
        }
        if method == "GET" {
            return self.page(query);
        }
        let written: Value = serde_json::from_slice(body).unwrap();
        if path.ends_with("/cleared") {
            let position = written["position"].as_u64().unwrap();
            self.cleared.fetch_max(position, Ordering::Relaxed);
            return Value::Null;
        }
        let encoded = written["body"].as_str().unwrap();
        let content: Value = serde_json::from_slice(&BASE64.decode(encoded).unwrap()).unwrap();
        let id = Uuid::parse_str(path.rsplit('/').next().unwrap()).unwrap();
        self.store(
            id,
            content["kind"].as_str().unwrap(),
            content["version"].as_u64().unwrap(),
            encoded,
            written["signature"].as_str().unwrap(),
        )
    }

    /// Whether this writes a new item that is there already.
    fn has(&self, line: &str, body: &[u8]) -> bool {
        let new = serde_json::from_slice::<Value>(body)
            .is_ok_and(|written| written["expectedVersion"] == 0);
        let items = self.items.lock().unwrap();
        new && items
            .iter()
            .any(|item| line.ends_with(item["id"].as_str().unwrap()))
    }

    fn take_requests(&self) -> Vec<String> {
        std::mem::take(&mut *self.requests.lock().unwrap())
            .into_iter()
            .map(|line| line.replace(&self.project.to_string(), "PROJECT"))
            .collect()
    }
}

async fn fake_project() -> (
    tempfile::TempDir,
    BackendClient,
    Credentials,
    Arc<FakeProject>,
) {
    let (keys, identity) = person();
    let user = identity.user_id.clone();
    let (project, mut cached, key) = signed_project(&keys, &identity);
    cached.members_checked = Some(tokio::time::Instant::now());
    let fake = Arc::new(FakeProject::new(project, key, Arc::new(keys), user));
    let server = Arc::clone(&fake);
    let address = serve(move |request| {
        if let Some(answer) = admits(&request.line) {
            return answer;
        }
        if request.line.starts_with("PUT ")
            && let Some(refusal) = server.refusals.lock().unwrap().pop_front()
        {
            server.requests.lock().unwrap().push(request.line.clone());
            return (403, refusal);
        }
        if server.has(&request.line, &request.body) {
            return (409, json!({"error": "This item is there."}));
        }
        let answer = server.answer(&request.line, &request.body);
        if server.loses.swap(false, Ordering::Relaxed) {
            return (502, Value::Null);
        }
        (200, answer)
    })
    .await;
    let (storage, network) = client(&address);
    let keys = Arc::clone(&fake.keys);
    let credentials = device(&network, &fake.user, keys, [(project, cached)]).await;
    (storage, network, credentials, fake)
}

fn texts(snapshot: &Snapshot) -> Vec<&str> {
    snapshot
        .messages
        .iter()
        .map(|message| message.text.as_str())
        .collect()
}

#[tokio::test]
async fn a_project_adds_what_is_new_and_starts_again_when_the_server_lost_something() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    let sync = async || {
        assert!(
            network
                .sync_project(&credentials, project, None)
                .await
                .unwrap()
        );
        credentials.projects().await.unwrap().show(project).unwrap()
    };
    let id = Uuid::now_v7();
    let mut task: projects::Task = serde_json::from_value(json!({
        "id":id,"version":1,"title":"Ship it","description":"","closed":false,"assignedTo":null,
        "assignedName":null,"terminalId":null,"repositoryIds":[],"note":null,"issue":null
    }))
    .unwrap();
    fake.add(Uuid::now_v7(), 1, &message("one"));
    fake.add(id, 1, &Payload::Task { task: task.clone() });
    assert_eq!(texts(&sync().await), ["one"]);
    fake.take_requests();

    fake.add(Uuid::now_v7(), 1, &message("two"));
    task.closed = true;
    let latest = fake.add(id, 2, &Payload::Task { task });
    let shown = sync().await;
    assert_eq!(
        fake.take_requests(),
        ["GET /api/projects/PROJECT/content?limit=200&after=2"]
    );
    assert_eq!(texts(&shown), ["one", "two"]);
    assert!(shown.tasks[0].closed && shown.tasks[0].version == 2);

    fake.items.lock().unwrap().truncate(1);
    assert!(
        !network
            .load_project(&credentials, project, None, 0)
            .await
            .unwrap()
    );
    let retained = credentials.projects().await.unwrap().view(project).unwrap();
    assert_eq!(
        (retained.sequence, retained.tasks[0].closed),
        (latest, true),
        "a late cold load must not replace the live project"
    );
    let shown = sync().await;
    assert_eq!((shown.sequence, shown.tasks), (1, Vec::new()));
}

#[tokio::test]
async fn a_cold_project_does_not_show_messages_cleared_between_its_pages() {
    let (_root, _network, credentials, fake) = fake_project().await;
    let erased = fake.add(Uuid::now_v7(), 1, &message("before the clear"));
    fake.add(Uuid::now_v7(), 1, &message("kept"));
    let page = |query| serde_json::from_value(fake.page(query)).unwrap();
    let messages = page("kind=message&before=100");
    fake.cleared.store(erased, Ordering::Relaxed);
    let mut cache = credentials.projects().await.unwrap();
    assert!(
        cache
            .install_pages(
                fake.project,
                None,
                [
                    (true, vec![messages]),
                    (false, vec![page("kind=task")]),
                    (false, vec![page("kind=repository")])
                ],
            )
            .unwrap()
    );
    let view = cache.show(fake.project).unwrap();
    assert_eq!(view.cleared_position, erased);
    assert_eq!(texts(&view), ["kept"]);
}

#[tokio::test]
async fn paging_back_can_be_the_first_news_of_an_account_deletion() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    fake.add(Uuid::now_v7(), 1, &message("removed"));
    network
        .sync_project(&credentials, project, None)
        .await
        .unwrap();
    fake.items.lock().unwrap().clear();
    fake.purge.store(2, Ordering::Relaxed);
    let (cache, page) = network
        .older_messages(&credentials, project, 5)
        .await
        .unwrap();
    assert_eq!(page.last_message_purge_sequence, 2);
    assert!(page.messages.is_empty());
    assert!(cache.view(project).unwrap().messages.is_empty());
}

#[tokio::test]
async fn an_account_purge_replaces_even_an_empty_history_and_rejects_stale_pages() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    fake.add(Uuid::now_v7(), 1, &message("removed"));
    network
        .sync_project(&credentials, project, None)
        .await
        .unwrap();
    let before = credentials.projects().await.unwrap().show(project).unwrap();
    assert_eq!(texts(&before), ["removed"]);
    let old = std::mem::take(&mut *fake.items.lock().unwrap());
    fake.purge.store(2, Ordering::Relaxed);
    assert!(
        network
            .sync_project(&credentials, project, Some(2))
            .await
            .unwrap()
    );
    let after = credentials.projects().await.unwrap().show(project).unwrap();
    assert_eq!(after.last_message_purge_sequence, 2);
    assert!(after.messages.is_empty());

    *fake.items.lock().unwrap() = old;
    fake.purge.store(0, Ordering::Relaxed);
    assert!(matches!(
        network.older_messages(&credentials, project, 5).await,
        Err(Error::Busy)
    ));
    assert!(matches!(
        network.sync_project(&credentials, project, None).await,
        Err(Error::Busy)
    ));
    assert!(
        credentials
            .projects()
            .await
            .unwrap()
            .show(project)
            .unwrap()
            .messages
            .is_empty()
    );
}

#[tokio::test]
async fn a_post_keeps_its_own_item_and_reads_only_what_others_wrote_in_between() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    fake.add(Uuid::now_v7(), 1, &message("before"));
    network
        .sync_project(&credentials, project, None)
        .await
        .unwrap();
    // Whether the sync after this post had something to read.
    let post = async |text: &str| {
        let id = Uuid::now_v7();
        let sequence = network
            .project_write(&credentials, project, id, 0, &message(text))
            .await
            .unwrap();
        network
            .sync_project(&credentials, project, Some(sequence))
            .await
            .unwrap()
    };
    assert!(!post("mine").await);
    fake.add(Uuid::now_v7(), 1, &message("theirs"));
    assert!(post("again").await);
    let shown = credentials.projects().await.unwrap().show(project).unwrap();
    assert_eq!(texts(&shown), ["before", "mine", "theirs", "again"]);
}

/// The server took the message, and its answer got lost. The message goes out again and stands there once.
#[tokio::test]
async fn a_message_goes_out_again_and_arrives_once() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    fake.add(Uuid::now_v7(), 1, &message("before"));
    network
        .sync_project(&credentials, project, None)
        .await
        .unwrap();
    fake.loses.store(true, Ordering::Relaxed);
    let command = json!({"type":"project.act","requestId":Uuid::now_v7(),"projectId":project,
        "action":{"type":"post","text":"mine"}});
    let command = serde_json::from_value(command).unwrap();
    let mut events = network.events();
    drop(network.execute(&command, None).await.unwrap());
    let told = heard(&mut events);
    assert_eq!(texts(&shown(told.last().unwrap())), ["before", "mine"]);
    assert_eq!(fake.items.lock().unwrap().len(), 2);
}

fn shown(event: &NetworkEvent) -> Snapshot {
    let NetworkEvent::App(EventBody::ProjectSnapshot { content }) = event else {
        panic!("this event shows no project");
    };
    content.clone()
}

async fn act(network: &BackendClient, project: Uuid, action: Value) -> Snapshot {
    let action = serde_json::from_value(action).unwrap();
    let request = Uuid::now_v7().to_string();
    let mut events = network.events();
    let done = network.act_in_project(project, &request, action).await;
    drop(done.unwrap());
    shown(&heard(&mut events)[0])
}

fn kept(snapshot: &Snapshot) -> Vec<(u64, &str, bool, Option<&str>)> {
    snapshot
        .messages
        .iter()
        .map(|message| {
            (
                message.position,
                message.text.as_str(),
                message.deleted,
                message.agent.as_deref(),
            )
        })
        .collect()
}

#[tokio::test]
async fn reading_older_messages_also_delivers_new_posts_consumed_by_the_sync() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    for _ in 0..=SHOWN_MESSAGES {
        fake.add(Uuid::now_v7(), 1, &message("earlier"));
    }
    let first = act(&network, project, json!({"type":"read"})).await;
    let before = first.messages[0].position;
    assert_eq!(before, 2);
    let newest = fake.add(Uuid::now_v7(), 1, &message("just arrived"));
    let read = async || {
        let request = Uuid::now_v7().to_string();
        let older = Action::Read {
            before: Some(before),
        };
        let mut events = network.events();
        let done = network.act_in_project(project, &request, older).await;
        drop(done.unwrap());
        heard(&mut events)
    };
    let told = read().await;
    let [
        live,
        NetworkEvent::App(EventBody::ProjectEarlier { content: page, .. }),
    ] = &told[..]
    else {
        panic!("no older messages after what is new");
    };
    assert_eq!(shown(live).messages.last().unwrap().text, "just arrived");
    assert_eq!(kept(page), [(1, "earlier", false, None)]);
    assert!(
        !network
            .sync_project(&credentials, project, Some(newest))
            .await
            .unwrap()
    );
    assert_eq!(read().await.len(), 1, "only the older messages");

    // A reply already in flight can contain the message as it was before deletion.
    let old = fake.items.lock().unwrap().clone();
    let id = Uuid::parse_str(&page.messages[0].id).unwrap();
    fake.add(id, 2, &Payload::DeletedMessage { agent: None });
    network
        .sync_project(&credentials, project, None)
        .await
        .unwrap();
    let deleted = std::mem::replace(&mut *fake.items.lock().unwrap(), old);
    let stale = network.older_messages(&credentials, project, before).await;
    assert!(
        matches!(stale, Err(Error::Busy)),
        "an earlier reply exposed deleted text"
    );
    *fake.items.lock().unwrap() = deleted;
    let (_, latest) = network
        .older_messages(&credentials, project, before)
        .await
        .unwrap();
    assert_eq!(kept(&latest), [(1, "", true, None)]);
}

#[tokio::test]
async fn a_deleted_message_keeps_its_place_and_loses_its_text_on_every_device() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    let (mine, theirs) = (Uuid::now_v7(), Uuid::now_v7());
    let by_agent = Payload::Message {
        text: "two".into(),
        author_name: "Alice".into(),
        agent: Some("Claude".into()),
        terminal_id: None,
    };
    fake.add(Uuid::now_v7(), 1, &message("one"));
    fake.add(mine, 1, &by_agent);
    fake.add(theirs, 1, &message("three"));
    network
        .sync_project(&credentials, project, None)
        .await
        .unwrap();
    credentials.projects().await.unwrap().show(project).unwrap();

    let delete = json!({"type":"deleteMessage","messageId":mine});
    let deleted = act(&network, project, delete).await;
    assert_eq!(
        kept(&deleted),
        [
            (1, "one", false, None),
            (2, "", true, Some("Claude")),
            (3, "three", false, None)
        ]
    );
    fake.add(theirs, 2, &Payload::DeletedMessage { agent: None });
    fake.add(mine, 1, &by_agent);
    assert!(
        network
            .sync_project(&credentials, project, None)
            .await
            .unwrap()
    );
    let shown = credentials.projects().await.unwrap().show(project).unwrap();
    assert_eq!(
        kept(&shown),
        [
            (1, "one", false, None),
            (2, "", true, Some("Claude")),
            (3, "", true, None)
        ],
        "a server that serves a deleted message again does not bring back its text"
    );
}

fn message_at(position: u64, deleted: bool) -> projects::Message {
    projects::Message {
        id: position.to_string(),
        position,
        author_id: "user".into(),
        author_name: "Alice".into(),
        agent: None,
        terminal_id: None,
        text: String::new(),
        deleted,
        created_at: String::new(),
    }
}

#[test]
fn old_pages_cannot_resurrect_cleared_or_deleted_messages() {
    let project = Uuid::now_v7();
    for cleared in 0..=5 {
        for deleted in 0..32 {
            let mut content = Content::default();
            let was_deleted = |position: u64| deleted & (1 << (position - 1)) != 0;
            for position in 1..=5 {
                content.keep(message_at(position, false));
            }
            content.show(project);
            for position in (1..=5).filter(|&p| was_deleted(p)) {
                content.keep(message_at(position, true));
            }
            content.clear(cleared);
            for position in (1..=5).rev() {
                content.keep(message_at(position, false));
            }
            let page = content.show(project);
            let messages = page.messages.iter().map(|m| (m.position, m.deleted));
            assert!(messages.eq((cleared + 1..=5).map(|p| (p, was_deleted(p)))));
            assert!(page.replacements.is_empty());
        }
    }
}

#[test]
fn a_deletion_changes_only_the_message_of_its_own_id_and_author() {
    let project = Uuid::now_v7();
    let mut content = Content {
        has_older: true,
        ..Content::default()
    };
    for position in 51..=60 {
        content.keep(message_at(position, false));
    }
    content.show(project);
    let mut elsewhere = message_at(52, true);
    elsewhere.position = 51;
    let mut other_author = message_at(53, true);
    other_author.author_id = "someone else".into();
    let mut never_shown = message_at(52, true);
    never_shown.position = 10;
    let mut other_older = message_at(20, true);
    other_older.author_id = "someone else".into();
    let mut page = Content::default();
    for position in [20, 30] {
        page.keep(message_at(position, false));
    }
    let mut cache = ProjectCache::default();
    cache.contents.insert(project, content);
    cache.remember_older(project, &page);
    let content = cache.contents.get_mut(&project).unwrap();
    for deletion in [
        elsewhere,
        other_author,
        never_shown,
        other_older,
        message_at(54, true),
        message_at(30, true),
    ] {
        content.keep(deletion);
    }
    let shown = content.show(project);
    assert_eq!(
        shown
            .messages
            .iter()
            .filter(|message| message.deleted)
            .map(|message| message.position)
            .collect::<Vec<_>>(),
        [54]
    );
    assert_eq!(
        shown
            .replacements
            .iter()
            .map(|message| message.position)
            .collect::<Vec<_>>(),
        [30]
    );
}

#[test]
fn a_snapshot_has_the_newest_hundred_messages_and_every_message_not_shown_yet() {
    let project = Uuid::now_v7();
    let mut content = Content::default();
    let add = |content: &mut Content, positions: std::ops::RangeInclusive<u64>| {
        for position in positions {
            content.keep(message_at(position, false));
        }
        content.trim();
    };
    let range = |snapshot: &Snapshot| {
        (
            snapshot.messages.first().map(|m| m.position),
            snapshot.messages.len(),
            snapshot.has_older,
        )
    };
    add(&mut content, 1..=150);
    assert_eq!(range(&content.show(project)), (Some(51), 100, true));
    add(&mut content, 151..=270);
    assert_eq!(range(&content.show(project)), (Some(151), 120, true));
    add(&mut content, 271..=275);
    assert_eq!(range(&content.show(project)), (Some(176), 100, true));
    add(&mut content, 276..=1300);
    assert_eq!(
        content
            .messages
            .first_key_value()
            .map(|(position, _)| *position),
        Some(276)
    );
    assert_eq!(range(&content.show(project)), (Some(276), 1025, true));
    add(&mut content, 1301..=1301);
    assert_eq!(content.messages.len(), KEPT_MESSAGES);
}

async fn dosi_project() -> (
    tempfile::TempDir,
    BackendClient,
    Credentials,
    Arc<FakeProject>,
) {
    let (root, network, credentials, fake) = fake_project().await;
    let mut cache = credentials.projects().await.unwrap();
    cache.hidden.insert(Hidden::Dosi, fake.project);
    drop(cache);
    (root, network, credentials, fake)
}

fn reply(text: String) -> crate::dosi::DosiRecord {
    use crate::dosi::{DosiBody, DosiItem, DosiRecord};
    DosiRecord::Item {
        conversation: Uuid::now_v7().to_string(),
        item: DosiItem {
            id: Uuid::now_v7().to_string(),
            turn: Uuid::now_v7().to_string(),
            at: 1234,
            computer: None,
            body: DosiBody::Text {
                text,
                live: false,
                emotion: Some(crate::speech::Emotion::Reassuringly),
            },
        },
    }
}

#[tokio::test]
async fn a_complete_dosi_reply_fits_one_signed_message_even_with_json_escapes() {
    let (_root, network, credentials, fake) = dosi_project().await;
    let user = credentials.user_id.parse().unwrap();
    let record = reply("\t\\\"\n".repeat(64 * 1024));
    assert_eq!(network.dosi_write(user, record.clone()).await.unwrap(), 1);
    {
        let items = fake.items.lock().unwrap();
        assert_eq!(items.len(), 1);
        let bytes = BASE64.decode(items[0]["body"].as_str().unwrap()).unwrap();
        assert!(bytes.len() > PROJECT_ITEM_BYTES);
        assert!(bytes.len() <= crate::limits::DOSI_MESSAGE_BYTES);
    }
    let log = network.dosi_read(user, 0).await.unwrap();
    assert_eq!(log.entries.len(), 1);
    assert_eq!(log.entries[0].record, record);
}

#[tokio::test]
async fn only_a_quota_refusal_can_shorten_a_dosi_reply_and_it_does_not_revoke_access() {
    use crate::dosi::{DosiBody, DosiRecord};
    let (_root, network, credentials, fake) = dosi_project().await;
    let user = credentials.user_id.parse().unwrap();
    let full = json!({"error": "Full", "limit": "project-data", "most": 131072});
    fake.refusals.lock().unwrap().push_back(full.clone());
    let long = reply("東京🌊".repeat(16 * 1024));
    network.dosi_write(user, long.clone()).await.unwrap();
    let writes = fake.take_requests();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0], writes[1]);
    let saved = network.dosi_read(user, 0).await.unwrap();
    let DosiRecord::Item { item, .. } = &saved.entries[0].record else {
        panic!()
    };
    assert!(matches!(&item.body, DosiBody::Text { text, .. }
        if text.ends_with('…') && text.len() <= crate::dosi::MAX_MESSAGE_BYTES));
    fake.take_requests();
    fake.refusals.lock().unwrap().push_back(full);
    let begin = DosiRecord::Begin {
        conversation: Uuid::now_v7().to_string(),
    };
    assert!(network.dosi_write(user, begin).await.is_err());
    assert_eq!(fake.take_requests().len(), 1);
    assert_eq!(
        network.pinned_hidden(&credentials, Hidden::Dosi).unwrap(),
        Some(fake.project)
    );
    fake.refusals
        .lock()
        .unwrap()
        .push_back(json!({"error": "Access denied"}));
    assert!(network.dosi_write(user, long).await.is_err());
    assert_eq!(fake.take_requests().len(), 1);
    assert_eq!(
        network.pinned_hidden(&credentials, Hidden::Dosi).unwrap(),
        None
    );
}

#[cfg(feature = "host")]
fn workspace_write(file: DosiFile, text: Option<&str>, before: &str) -> WorkspaceWrite {
    WorkspaceWrite {
        edit: WorkspaceEdit {
            file,
            text: text.map(str::to_owned),
        },
        base: crate::hex::sha256_hex(before.as_bytes()),
        previous: None,
    }
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_dosi_edit_waits_for_project_keys_but_not_for_an_invalid_signature() {
    let (_root, network, credentials, fake) = dosi_project().await;
    let user = credentials.user_id.parse().unwrap();
    let write = workspace_write(DosiFile::Instructions, Some("New"), "Before");
    let key = credentials
        .projects()
        .await
        .unwrap()
        .projects
        .get_mut(&fake.project)
        .unwrap()
        .keys
        .remove(&1)
        .unwrap();
    assert!(matches!(network.dosi_save(user, &write).await, Err(e) if e.retry_dosi_save()));

    fake.add(
        fake.project,
        1,
        &Payload::DosiInstructions {
            text: Some("Before".into()),
        },
    );
    assert!(matches!(network.dosi_save(user, &write).await, Err(e) if e.retry_dosi_save()));
    let item: Item = serde_json::from_value(fake.items.lock().unwrap()[0].clone()).unwrap();
    // A key can go missing between a successful initial check and page arrival.
    assert!(matches!(
        credentials.projects().await.unwrap().projects[&fake.project].synced_payload(
            fake.project,
            &item,
            crate::limits::PROJECT_ITEM_BYTES,
        ),
        Err(Error::ProjectKeysPending)
    ));
    assert!(
        fake.take_requests()
            .iter()
            .all(|request| request.starts_with("GET "))
    );
    credentials
        .projects()
        .await
        .unwrap()
        .projects
        .get_mut(&fake.project)
        .unwrap()
        .keys
        .insert(1, key);
    assert!(matches!(
        network.dosi_save(user, &write).await,
        Ok(WorkspaceResult::Confirmed(2))
    ));

    fake.items.lock().unwrap()[0]["signature"] = json!("");
    assert!(matches!(network.dosi_save(user, &write).await, Err(e) if !e.retry_dosi_save()));
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_dosi_sync_queued_by_another_account_cannot_use_the_current_project() {
    let (_root, network, _, fake) = dosi_project().await;
    let other = Uuid::now_v7();
    let write = workspace_write(DosiFile::Memory, Some("Private"), "");
    assert!(matches!(
        network.dosi_save(other, &write).await,
        Err(Error::Stale)
    ));
    assert!(matches!(
        network.dosi_write(other, reply("Mine".into())).await,
        Err(Error::Stale)
    ));
    assert!(matches!(
        network.dosi_read(other, 0).await,
        Err(Error::Stale)
    ));
    assert!(fake.take_requests().is_empty());
}

#[cfg(feature = "host")]
#[tokio::test]
async fn dosi_keeps_its_records_and_instructions_in_its_own_project() {
    use crate::dosi::{DosiRecord, SharedText};
    let (_root, network, credentials, fake) = dosi_project().await;
    let user = credentials.user_id.parse().unwrap();
    let save = async |file, text: Option<&str>, before: &str| {
        let write = workspace_write(file, text, before);
        network.dosi_save(user, &write).await.unwrap()
    };
    let text = |text: Option<&str>| {
        Some(SharedText {
            text: text.map(str::to_owned),
        })
    };
    let begin = DosiRecord::Begin {
        conversation: Uuid::now_v7().to_string(),
    };
    assert_eq!(network.dosi_write(user, begin.clone()).await.unwrap(), 1);
    fake.add(Uuid::now_v7(), 1, &message("not for Dosi"));
    let brief = Some("Be brief.");
    save(DosiFile::Instructions, brief, "").await;
    assert!(matches!(
        save(DosiFile::Instructions, brief, "").await,
        WorkspaceResult::Confirmed(3)
    ));
    assert!(matches!(
        save(DosiFile::Instructions, None, "An older version").await,
        WorkspaceResult::Changed(_)
    ));
    let log = network.dosi_read(user, 0).await.unwrap();
    assert_eq!(
        log.entries
            .iter()
            .map(|entry| (entry.sequence, entry.mine, &entry.record))
            .collect::<Vec<_>>(),
        [(1, true, &begin)]
    );
    assert_eq!((log.files.instructions, log.sequence), (text(brief), 3));
    assert_eq!(
        log.devices.iter().collect::<Vec<_>>(),
        [&fake.keys.device_id]
    );

    save(DosiFile::Instructions, None, "Be brief.").await;
    let memory = Some("# Memory\n\nPrefers terse answers.");
    save(DosiFile::Memory, memory, "").await;
    let later = network.dosi_read(user, 3).await.unwrap();
    assert_eq!(later.entries, Vec::new());
    assert_eq!(later.files.instructions, text(None));
    assert_eq!((later.files.memory, later.sequence), (text(memory), 5));

    let earlier = Some(Uuid::now_v7());
    network
        .keep_project(dosi::RECORDS, &credentials, earlier)
        .unwrap();
    assert!(network.dosi_read(user, 5).await.unwrap().reset);
    assert_eq!(network.dosi_read(user, 0).await.unwrap().sequence, 5);
    assert!(!network.dosi_read(user, 5).await.unwrap().reset);

    fake.items.lock().unwrap().truncate(1);
    assert!(network.dosi_read(user, 5).await.unwrap().reset);

    let mut listed = Catalog {
        dosi: Some(Uuid::now_v7()),
        ..Catalog::default()
    };
    network.learn_hidden(&credentials, &mut listed).await;
    assert_eq!(
        credentials.projects().await.unwrap().hidden[&Hidden::Dosi],
        fake.project
    );
}

#[tokio::test]
async fn dosi_uses_no_project_that_someone_else_can_read() {
    use crate::dosi::DosiRecord;
    let (_root, network, credentials, fake) = dosi_project().await;
    let user = credentials.user_id.parse().unwrap();
    let project = fake.project;
    let (_, friend) = person();
    let first = credentials.projects().await.unwrap().projects[&project].states[&1].clone();
    let mut shared = after(&first);
    shared.members.insert(friend.user_id.clone(), friend);
    let second = judged(&shared, &fake.keys, Some(&first)).unwrap();
    let mut cache = credentials.projects().await.unwrap();
    let cached = cache.projects.get_mut(&project).unwrap();
    cached.states.insert(2, second);
    drop(cache);
    fake.add(Uuid::now_v7(), 1, &message("not for Dosi"));
    let begin = DosiRecord::Begin {
        conversation: Uuid::now_v7().to_string(),
    };
    assert!(matches!(
        network.dosi_write(user, begin).await,
        Err(Error::Invalid { .. })
    ));
    assert!(matches!(
        network.dosi_read(user, 0).await,
        Err(Error::Invalid { .. })
    ));
    assert_eq!(fake.items.lock().unwrap().len(), 1);
    assert_eq!(
        network.pinned_hidden(&credentials, Hidden::Dosi).unwrap(),
        None
    );
}

#[tokio::test]
async fn a_project_that_this_device_cannot_read_stops_a_parting_only_when_the_other_is_in_it() {
    let server = Script::start().await;
    let (_root, network, user) = signed_in_at(&server.address).await;
    let credentials = network.credentials().unwrap();
    *credentials.account.projects.lock().await = ProjectCache::for_device(&credentials);
    let (without, with) = (Uuid::now_v7(), Uuid::now_v7());
    let other = Uuid::now_v7().to_string();
    let missing = (404, json!({"error": "Project keys are missing."}));
    let own = |id| json!({"id": id, "name": "Launch", "ownerUserId": user});
    let theirs = json!({"id": Uuid::now_v7(), "name": "Theirs", "ownerUserId": "someone"});
    let invited = json!({"id": Uuid::now_v7(), "projectId": Uuid::now_v7(), "projectName": "Garden",
        "inviterUserId": "someone", "inviterName": "Someone", "createdAt": "2026-10-01T00:00:00Z"});
    server.answers([
        (
            200,
            json!({"projects": [own(without), theirs, own(with)], "invitations": [invited]}),
        ),
        missing.clone(),
        (200, json!({"members": [{"userId": user}]})),
        missing,
        (
            200,
            json!({"members": [{"userId": user}, {"userId": other}]}),
        ),
    ]);
    assert!(matches!(
        network.end_projects_with(&credentials, &other).await,
        Err(Error::Backend { status: 404, .. })
    ));
    assert_eq!(
        server.asked(),
        [
            "GET /api/projects".to_owned(),
            format!("GET /api/projects/{without}/keys?afterVersion=0"),
            format!("GET /api/projects/{without}"),
            format!("GET /api/projects/{with}/keys?afterVersion=0"),
            format!("GET /api/projects/{with}"),
        ]
    );
}

#[tokio::test]
async fn owner_recovers_solo_project_only_when_every_prior_recipient_is_revoked() {
    let person = crate::identity::pins::tests::Fixture::new();
    let user = person.user.clone();
    let (project, computer, old_key) = signed_project(&person.a, &person.bundle);
    let first = computer.states[&1].clone();
    let mut cached = computer.clone();
    cached.keys.clear();
    let lookups = |bundle, keys| Lookups {
        bundles: BTreeMap::from([(user.clone(), bundle)]),
        keys: BTreeMap::from([(user.clone(), keys)]),
    };
    let (old, new) = (
        recipient_key(&person.a, &user),
        recipient_key(&person.b, &user),
    );
    let mut both = lookups(person.with_both(), vec![old, new.clone()]);
    let mut revoked = lookups(person.only_b(), vec![new]);

    let (_root, network) = fixture();
    let credentials = device(&network, &user, person.b, []).await;
    assert!(
        network
            .recover_owner_project_state(&credentials, &cached, &mut both)
            .await
            .unwrap()
            .is_none(),
        "must not reset epoch while an active recipient still holds epoch 1"
    );

    let (_mac_root, mac_network) = fixture();
    let mac = device(&mac_network, &user, person.a, []).await;
    let shared = mac_network
        .next_project_state(&mac, project, &computer, None, None, &mut both)
        .await
        .unwrap()
        .unwrap();
    let mut granted = sent(&shared, &first).state;
    let phone_key = project_crypto::unwrap(&granted, &user, &credentials.keys).unwrap();
    assert_eq!(phone_key.as_ref(), old_key.as_ref());
    granted.epoch += 1;
    assert!(judged(&granted, &mac.keys, Some(&first)).is_err());

    let recovered = network
        .recover_owner_project_state(&credentials, &cached, &mut revoked)
        .await
        .unwrap()
        .expect("expected fresh epoch when every prior recipient is revoked");
    let recovered = sent(&recovered, &first);
    assert_eq!((recovered.state.version, recovered.state.epoch), (2, 2));
    assert!(recovered.state.previous_key.is_none());
    let key = project_crypto::unwrap(&recovered.state, &user, &credentials.keys).unwrap();
    cached.keys.insert(2, key.clone());
    cached.states.insert(2, recovered);
    let kept = network
        .remember_project(&credentials, project, cached)
        .await
        .unwrap();
    assert!(!kept.keys.contains_key(&1));
    let writing = credentials
        .projects()
        .await
        .unwrap()
        .writing_key(project)
        .unwrap();
    assert_eq!((writing.epoch, writing.key.as_ref()), (2, key.as_ref()));

    #[cfg(feature = "host")]
    {
        let old = FakeProject::new(project, old_key, mac.keys, user);
        old.add(
            project,
            1,
            &Payload::DosiInstructions {
                text: Some("Old".into()),
            },
        );
        let mut known: Item = serde_json::from_value(old.items.lock().unwrap()[0].clone()).unwrap();
        let write = workspace_write(DosiFile::Instructions, Some("New"), "");
        let cache = credentials.projects().await.unwrap();
        assert!(
            cache.projects[&project]
                .synced_payload(project, &known, PROJECT_ITEM_BYTES)
                .unwrap()
                .is_none()
        );
        assert!(
            cache
                .check_dosi_write(project, &known, &write)
                .unwrap()
                .is_none()
        );
        known.signature.clear();
        assert!(cache.check_dosi_write(project, &known, &write).is_err());
    }
}
