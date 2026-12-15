use super::*;
use crate::{network::BackendConfig, projects::crypto_tests::person};

#[test]
fn received_content_requires_the_signed_identity_metadata_and_matching_project_key() {
    let (keys, identity) = person();
    let user = identity.user_id.clone();
    let anchor = identity.root().unwrap();
    let project = Uuid::now_v7();
    let key = project_crypto::secret().unwrap();
    let mut state = KeyState {
        project_id: project,
        owner_user_id: user.clone(),
        author_id: user.clone(),
        device_id: keys.device_id.clone(),
        version: 1,
        epoch: 1,
        created_at_ms: 2000,
        previous_hash: String::new(),
        members: BTreeMap::from([(user.clone(), identity)]),
        recipients: vec![],
        previous_key: None,
    };
    state.recipients.push(
        project_crypto::wrap(&state, &user, &keys.device_id, keys.project_public(), &key).unwrap(),
    );
    let (body, signature) =
        project_crypto::sign(project_crypto::STATE_DOMAIN, &keys, &state).unwrap();
    let verified = project_crypto::verify_state(
        &SignedState {
            version: 1,
            body,
            signature,
        },
        project,
        &user,
        &anchor,
        None,
    )
    .unwrap();
    let cached = CachedProject {
        states: BTreeMap::from([(1, verified)]),
        keys: BTreeMap::from([(1, key.clone())]),
        ..CachedProject::default()
    };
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
        matches!(BackendClient::project_payload(&cached,project,&item).unwrap(),Payload::Message { text,.. } if text == "Ready for review")
    );
    assert!(BackendClient::project_payload(&cached, Uuid::now_v7(), &item).is_err());
    let mut changed = item.clone();
    changed.version += 1;
    assert!(BackendClient::project_payload(&cached, project, &changed).is_err());
    changed = item.clone();
    changed.signature = BASE64.encode(vec![0; 3309]);
    assert!(BackendClient::project_payload(&cached, project, &changed).is_err());
    let mut missing = cached.clone();
    missing.keys.clear();
    assert!(BackendClient::project_payload(&missing, project, &item).is_err());
    missing = cached.clone();
    missing.states.clear();
    assert!(BackendClient::project_payload(&missing, project, &item).is_err());
    content.epoch = 2;
    (changed.body, changed.signature) =
        project_crypto::sign(project_crypto::CONTENT_DOMAIN, &keys, &content).unwrap();
    assert!(BackendClient::project_payload(&cached, project, &changed).is_err());
}

#[test]
fn friends_who_part_end_only_the_projects_that_one_of_them_owns() {
    let (mine, theirs, others, invited) = (
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    );
    let invitation = |id: Uuid, inviter: &str| {
        json!({"id": id, "projectId": Uuid::now_v7(), "projectName": "Next", "inviterUserId": inviter,
            "inviterName": inviter, "createdAt": "now"})
    };
    let list = json!({
        "projects": [
            {"id": mine, "name": "Mine", "ownerUserId": "me"},
            {"id": theirs, "name": "Theirs", "ownerUserId": "ex"},
            {"id": others, "name": "Others", "ownerUserId": "someone"},
        ],
        "invitations": [invitation(invited, "ex"), invitation(Uuid::now_v7(), "someone")],
    });
    assert_eq!(
        parting(&list, "me", "ex").unwrap(),
        Parting {
            own: vec![mine],
            leave: vec![theirs],
            reject: vec![invited],
        }
    );
}

#[tokio::test]
async fn a_device_with_new_keys_registers_its_own_project_key() {
    let (_root, network) = super::super::tests::fixture();
    let credentials = Credentials {
        user_id: Uuid::now_v7().to_string(),
        display_name: "You".to_owned(),
        token: Zeroizing::new("token".into()),
        keys: Arc::new(DeviceKeys::generate().unwrap()),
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
    network.register_project_key(&credentials).await.unwrap();
    let replaced = Credentials {
        keys: Arc::new(DeviceKeys::generate().unwrap()),
        ..credentials
    };
    assert!(matches!(
        network.register_project_key(&replaced).await,
        Err(Error::Unreachable)
    ));
}

fn signed_project(keys: &DeviceKeys, identity: IdentityBundle) -> (Uuid, CachedProject, Secret) {
    let user = identity.user_id.clone();
    let anchor = identity.root().unwrap();
    let project = Uuid::now_v7();
    let key = project_crypto::secret().unwrap();
    let mut state = KeyState {
        project_id: project,
        owner_user_id: user.clone(),
        author_id: user.clone(),
        device_id: keys.device_id.clone(),
        version: 1,
        epoch: 1,
        created_at_ms: 2000,
        previous_hash: String::new(),
        members: BTreeMap::from([(user.clone(), identity)]),
        recipients: vec![],
        previous_key: None,
    };
    state.recipients.push(
        project_crypto::wrap(&state, &user, &keys.device_id, keys.project_public(), &key).unwrap(),
    );
    let (body, signature) =
        project_crypto::sign(project_crypto::STATE_DOMAIN, keys, &state).unwrap();
    let signed = SignedState {
        version: 1,
        body,
        signature,
    };
    let verified = project_crypto::verify_state(&signed, project, &user, &anchor, None).unwrap();
    let cached = CachedProject {
        states: BTreeMap::from([(1, verified)]),
        keys: BTreeMap::from([(1, key.clone())]),
        ..CachedProject::default()
    };
    (project, cached, key)
}

fn state_signed(
    state: &KeyState,
    keys: &DeviceKeys,
    previous: Option<&VerifiedState>,
) -> VerifiedState {
    let (body, signature) =
        project_crypto::sign(project_crypto::STATE_DOMAIN, keys, state).unwrap();
    let owner = &state.owner_user_id;
    let anchor = state.members[owner].root().unwrap();
    let signed = SignedState {
        version: state.version,
        body,
        signature,
    };
    project_crypto::verify_state(&signed, state.project_id, owner, &anchor, previous).unwrap()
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
    let project = Uuid::now_v7();
    let first_key = project_crypto::secret().unwrap();
    let mut first = KeyState {
        project_id: project,
        owner_user_id: owner.clone(),
        author_id: owner.clone(),
        device_id: alice.device_id.clone(),
        version: 1,
        epoch: 1,
        created_at_ms: 2000,
        previous_hash: String::new(),
        members: BTreeMap::from([
            (owner.clone(), alice_identity.clone()),
            (member.clone(), bob_identity),
        ]),
        recipients: vec![],
        previous_key: None,
    };
    first.recipients = vec![
        project_crypto::wrap(
            &first,
            &owner,
            &alice.device_id,
            alice.project_public(),
            &first_key,
        )
        .unwrap(),
        project_crypto::wrap(
            &first,
            &member,
            &bob.device_id,
            bob.project_public(),
            &first_key,
        )
        .unwrap(),
    ];
    let first = state_signed(&first, &alice, None);
    let departure = |author: &DeviceKeys, author_id: &str, key: &Secret| {
        let mut left = first.state.clone();
        left.version = 2;
        left.epoch = 2;
        left.author_id = author_id.to_owned();
        left.device_id.clone_from(&author.device_id);
        left.previous_hash.clone_from(&first.hash);
        left.members.remove(&member);
        left.previous_key =
            Some(project_crypto::seal_previous(project, 2, key, &first_key).unwrap());
        left.recipients = vec![
            project_crypto::wrap(&left, &owner, &alice.device_id, alice.project_public(), key)
                .unwrap(),
        ];
        let left = state_signed(&left, author, Some(&first));
        CachedProject {
            states: BTreeMap::from([(1, first.clone()), (2, left)]),
            keys: BTreeMap::from([(1, first_key.clone()), (2, key.clone())]),
            ..CachedProject::default()
        }
    };
    let storage = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: "http://127.0.0.1:9/".parse().unwrap(),
        issuer: "http://127.0.0.1:9".into(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: storage.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let credentials = Credentials {
        user_id: owner.clone(),
        display_name: "You".to_owned(),
        token: Zeroizing::new("token".into()),
        keys: Arc::clone(&alice),
        enrolled: true,
        notice: None,
        generation: network.generation(),
        cancel: CancellationToken::new(),
    };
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
        generation: credentials.generation,
        projects: BTreeMap::from([(project, left.clone())]),
        ..ProjectCache::default()
    };
    assert!(cache.writing_key(&credentials, project).is_err());
    let body = network
        .next_project_state(&credentials, project, &left, None, None, &mut lookups())
        .await
        .unwrap()
        .expect("a new key");
    let signed = SignedState {
        version: 3,
        body: body["body"].as_str().unwrap().to_owned(),
        signature: body["signature"].as_str().unwrap().to_owned(),
    };
    let rotated = project_crypto::verify_state(
        &signed,
        project,
        &owner,
        &first.state.members[&owner].root().unwrap(),
        left.states.get(&2),
    )
    .unwrap();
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
        cache.writing_key(&credentials, project).unwrap().2.as_ref(),
        new_key.as_ref()
    );
}

#[tokio::test]
async fn a_device_keeps_the_project_state_that_it_signed_when_the_server_withholds_it() {
    let (alice, alice_identity) = person();
    let alice = Arc::new(alice);
    let (_, bob_identity) = person();
    let (owner, member) = (alice_identity.user_id.clone(), bob_identity.user_id.clone());
    let project = Uuid::now_v7();
    let key = project_crypto::secret().unwrap();
    let wrapped_for_alice = |state: &KeyState, key: &Secret| {
        vec![
            project_crypto::wrap(state, &owner, &alice.device_id, alice.project_public(), key)
                .unwrap(),
        ]
    };
    let mut first = KeyState {
        project_id: project,
        owner_user_id: owner.clone(),
        author_id: owner.clone(),
        device_id: alice.device_id.clone(),
        version: 1,
        epoch: 1,
        created_at_ms: 2000,
        previous_hash: String::new(),
        members: BTreeMap::from([
            (owner.clone(), alice_identity),
            (member.clone(), bob_identity),
        ]),
        recipients: vec![],
        previous_key: None,
    };
    first.recipients = wrapped_for_alice(&first, &key);
    let first = state_signed(&first, &alice, None);
    let next_key = project_crypto::secret().unwrap();
    let mut removed = first.state.clone();
    removed.version = 2;
    removed.epoch = 2;
    removed.previous_hash.clone_from(&first.hash);
    removed.members.remove(&member);
    removed.previous_key =
        Some(project_crypto::seal_previous(project, 2, &next_key, &key).unwrap());
    removed.recipients = wrapped_for_alice(&removed, &next_key);
    let (body, signature) =
        project_crypto::sign(project_crypto::STATE_DOMAIN, &alice, &removed).unwrap();

    let storage = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(storage.path().join("network")).unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: "http://127.0.0.1:9/".parse().unwrap(),
        issuer: "http://127.0.0.1:9".into(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: storage.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let credentials = Credentials {
        user_id: owner.clone(),
        display_name: "You".to_owned(),
        token: Zeroizing::new("token".into()),
        keys: Arc::clone(&alice),
        enrolled: true,
        notice: None,
        generation: network.generation(),
        cancel: CancellationToken::new(),
    };
    let withheld = CachedProject {
        states: BTreeMap::from([(1, first)]),
        keys: BTreeMap::from([(1, key)]),
        ..CachedProject::default()
    };
    *network.inner.projects.lock().await = ProjectCache {
        generation: credentials.generation,
        projects: BTreeMap::from([(project, withheld.clone())]),
        ..ProjectCache::default()
    };

    network
        .apply_own_state(
            &credentials,
            project,
            &json!({"body": body, "signature": signature}),
        )
        .await
        .unwrap();
    let kept = network.inner.projects.lock().await.projects[&project]
        .states
        .last_key_value()
        .map(|(version, state)| (*version, state.state.members.contains_key(&member)));
    assert_eq!(kept, Some((2, false)));
    let restarted = BackendClient::new(network.inner.config.clone()).unwrap();
    restarted.inner.projects.lock().await.generation = credentials.generation;
    assert!(
        restarted
            .remember_project(&credentials, project, withheld)
            .await
            .is_err()
    );
}

fn continued(keys: &DeviceKeys, cached: &CachedProject, created_at_ms: u64) -> CachedProject {
    let previous = cached.states.last_key_value().unwrap().1;
    let mut state = previous.state.clone();
    state.version += 1;
    state.created_at_ms = created_at_ms;
    state.previous_hash.clone_from(&previous.hash);
    let mut next = cached.clone();
    next.states
        .insert(state.version, state_signed(&state, keys, Some(previous)));
    next
}

#[tokio::test]
async fn a_check_that_read_an_older_project_history_takes_the_newer_one_that_continues_it() {
    let (keys, identity) = person();
    let user = identity.user_id.clone();
    let (project, first, _) = signed_project(&keys, identity);
    let second = continued(&keys, &first, 2000);
    let third = continued(&keys, &second, 2000);
    let fork = continued(&keys, &first, 2001);
    let storage = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(storage.path().join("network")).unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: "http://127.0.0.1:9/".parse().unwrap(),
        issuer: "http://127.0.0.1:9".into(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: storage.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let credentials = Credentials {
        user_id: user,
        display_name: "You".to_owned(),
        token: Zeroizing::new("token".into()),
        keys: Arc::new(keys),
        enrolled: true,
        notice: None,
        generation: network.generation(),
        cancel: CancellationToken::new(),
    };
    network.inner.projects.lock().await.generation = credentials.generation;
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
}

impl FakeProject {
    fn add(&self, id: Uuid, version: u64, payload: &Payload) -> u64 {
        let kind = match payload {
            Payload::Message { .. } | Payload::DeletedMessage { .. } | Payload::Dosi { .. } => {
                "message"
            }
            Payload::Task { .. }
            | Payload::DosiInstructions { .. }
            | Payload::DosiMemory { .. }
            | Payload::Note { .. } => "task",
            Payload::Repository { .. } => "repository",
        };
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
        json!({"projectId":self.project,"sequence":Self::sequence(&items),"keyVersion":1,"hasMore":has_more,
            "historyTrimmed":trimmed,"clearedPosition":cleared,"items":selected})
    }

    fn answer(&self, line: &str, body: &[u8]) -> Value {
        let (method, target) = line.split_once(' ').unwrap();
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        match path {
            "/health/ready" => return crate::network::http::current_versions(),
            "/api/me/devices/challenge" => {
                return json!({"challengeId": Uuid::now_v7(), "challengeBytes": BASE64.encode([7; 32])});
            }
            "/api/me/device-sessions" => return json!({"session": "fixture-session"}),
            _ => {}
        }
        self.requests.lock().unwrap().push(line.to_owned());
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
    let (project, cached, key) = signed_project(&keys, identity);
    let fake = Arc::new(FakeProject {
        project,
        key,
        keys: Arc::new(keys),
        user,
        items: std::sync::Mutex::default(),
        requests: std::sync::Mutex::default(),
        refusals: std::sync::Mutex::default(),
        trimmed: AtomicBool::default(),
        cleared: AtomicU64::default(),
    });
    let server = Arc::clone(&fake);
    let address = crate::network::fake_backend::serve(move |request| {
        if request.line.starts_with("PUT ")
            && let Some(refusal) = server.refusals.lock().unwrap().pop_front()
        {
            server.requests.lock().unwrap().push(request.line.clone());
            return (403, refusal);
        }
        (200, server.answer(&request.line, &request.body))
    })
    .await;
    let storage = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address,
        client_id: "test".into(),
        scopes: vec![],
        data_root: storage.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let credentials = Credentials {
        user_id: fake.user.clone(),
        display_name: "You".to_owned(),
        token: Zeroizing::new("token".into()),
        keys: Arc::clone(&fake.keys),
        enrolled: true,
        notice: None,
        generation: network.generation(),
        cancel: CancellationToken::new(),
    };
    *network.inner.projects.lock().await = ProjectCache {
        generation: credentials.generation,
        projects: BTreeMap::from([(project, cached)]),
        registered: Some(fake.keys.device_id.clone()),
        ..ProjectCache::default()
    };
    (storage, network, credentials, fake)
}

#[tokio::test]
async fn a_project_reads_only_the_items_after_the_sequence_that_it_has() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    let task = Uuid::now_v7();
    let mut first: projects::Task = serde_json::from_value(json!({
        "id":task,"version":1,"title":"Ship it","description":"","closed":false,"assignedTo":null,
        "assignedName":null,"terminalId":null,"repositoryIds":[],"note":null,"issue":null
    }))
    .unwrap();
    fake.add(Uuid::now_v7(), 1, &message("one"));
    fake.add(Uuid::now_v7(), 1, &message("two"));
    fake.add(
        task,
        1,
        &Payload::Task {
            task: first.clone(),
        },
    );
    assert!(
        network
            .sync_project(&credentials, project, None)
            .await
            .unwrap()
    );
    assert_eq!(fake.take_requests().len(), 3);
    let shown = network.show_project(&credentials, project).await.unwrap();
    assert_eq!(shown.messages.len(), 2);
    assert_eq!(shown.sequence, 3);

    fake.add(Uuid::now_v7(), 1, &message("three"));
    first.closed = true;
    let latest = fake.add(task, 2, &Payload::Task { task: first });
    assert!(
        network
            .sync_project(&credentials, project, None)
            .await
            .unwrap()
    );
    assert_eq!(
        fake.take_requests(),
        ["GET /api/projects/PROJECT/content?limit=200&after=3"]
    );
    let shown = network.show_project(&credentials, project).await.unwrap();
    assert_eq!(
        shown
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["one", "two", "three"]
    );
    assert!(shown.tasks[0].closed && shown.tasks[0].version == 2);

    assert!(
        !network
            .sync_project(&credentials, project, Some(latest))
            .await
            .unwrap()
    );
    assert_eq!(fake.take_requests(), Vec::<String>::new());

    fake.items.lock().unwrap().truncate(1);
    assert!(
        !network
            .load_project(&credentials, project, None)
            .await
            .unwrap()
    );
    let retained = network.project_view(&credentials, project).await.unwrap();
    assert_eq!(retained.sequence, latest);
    assert!(
        retained.tasks[0].closed,
        "a late cold load must not replace the live project"
    );
    fake.take_requests();
    assert!(
        network
            .sync_project(&credentials, project, None)
            .await
            .unwrap()
    );
    assert_eq!(fake.take_requests().len(), 4);
    let shown = network.show_project(&credentials, project).await.unwrap();
    assert_eq!(shown.sequence, 1);
    assert_eq!(shown.tasks, Vec::new());
}

#[tokio::test]
async fn a_cold_project_does_not_show_messages_cleared_between_its_pages() {
    let (_root, network, credentials, fake) = fake_project().await;
    let erased = fake.add(Uuid::now_v7(), 1, &message("before the clear"));
    fake.add(Uuid::now_v7(), 1, &message("kept"));
    let page = |query| serde_json::from_value(fake.page(query)).unwrap();
    let messages = page("kind=message&before=100");
    fake.cleared.store(erased, Ordering::Relaxed);
    let mut cache = network.inner.projects.lock().await;
    assert!(
        cache
            .install_pages(
                &credentials,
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
    let view = cache.show(&credentials, fake.project).unwrap();
    assert_eq!(view.cleared_position, erased);
    assert_eq!(
        view.messages
            .iter()
            .map(|message| message.text.as_str())
            .collect::<Vec<_>>(),
        ["kept"]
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
    fake.take_requests();

    let posted = Uuid::now_v7();
    let sequence = network
        .project_write(
            &credentials,
            project,
            posted,
            "message",
            0,
            &message("mine"),
        )
        .await
        .unwrap();
    assert!(
        !network
            .sync_project(&credentials, project, Some(sequence))
            .await
            .unwrap()
    );
    assert_eq!(
        fake.take_requests(),
        [format!("PUT /api/projects/PROJECT/content/{posted}")]
    );

    fake.add(Uuid::now_v7(), 1, &message("theirs"));
    let sequence = network
        .project_write(
            &credentials,
            project,
            Uuid::now_v7(),
            "message",
            0,
            &message("again"),
        )
        .await
        .unwrap();
    assert!(
        network
            .sync_project(&credentials, project, Some(sequence))
            .await
            .unwrap()
    );
    assert_eq!(fake.take_requests().len(), 2);
    let shown = network.show_project(&credentials, project).await.unwrap();
    assert_eq!(
        shown
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["before", "mine", "theirs", "again"]
    );
}

async fn act(
    network: &BackendClient,
    credentials: &Credentials,
    project: Uuid,
    action: Value,
) -> Snapshot {
    *network.inner.credentials.write().unwrap() = Some(credentials.clone());
    let mut cache = network.inner.projects.lock().await;
    cache.projects.get_mut(&project).unwrap().members_checked = Some(tokio::time::Instant::now());
    drop(cache);
    let events = network
        .act_in_project(&json!({"projectId":project,"requestId":Uuid::now_v7(),"action":action}))
        .await
        .unwrap();
    serde_json::from_value(events[0]["content"].clone()).unwrap()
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
    let first = act(&network, &credentials, project, json!({"type":"read"})).await;
    let before = first.messages[0].position;
    assert_eq!(before, 2);
    let newest = fake.add(Uuid::now_v7(), 1, &message("just arrived"));
    let read = || json!({"projectId":project, "requestId":Uuid::now_v7(), "action":{"type":"read","before":before}});
    let events = network.act_in_project(&read()).await.unwrap();
    assert_eq!(events[0]["type"], "project.snapshot");
    let live: Snapshot = serde_json::from_value(events[0]["content"].clone()).unwrap();
    assert_eq!(live.messages.last().unwrap().text, "just arrived");
    assert_eq!(events[1]["type"], "project.result");
    let page: Snapshot = serde_json::from_value(events[1]["content"].clone()).unwrap();
    assert_eq!(kept(&page), [(1, "earlier", false, None)]);
    assert!(
        !network
            .sync_project(&credentials, project, Some(newest))
            .await
            .unwrap()
    );
    let unchanged = network.act_in_project(&read()).await.unwrap();
    assert_eq!(unchanged.len(), 1);
    assert_eq!(unchanged[0]["type"], "project.result");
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
    network.show_project(&credentials, project).await.unwrap();

    let deleted = act(
        &network,
        &credentials,
        project,
        json!({"type":"deleteMessage","messageId":mine}),
    )
    .await;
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
    let shown = network.show_project(&credentials, project).await.unwrap();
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
    let project = fake.project;
    {
        let mut cache = network.inner.projects.lock().await;
        cache.hidden.insert(Hidden::Dosi, project);
        if let Some(cached) = cache.projects.get_mut(&project) {
            cached.members_checked = Some(tokio::time::Instant::now());
        }
    }
    *network.inner.credentials.write().unwrap() = Some(credentials.clone());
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
            body: DosiBody::Text { text, live: false },
        },
    }
}

#[tokio::test]
async fn a_complete_dosi_reply_fits_one_signed_message_even_with_json_escapes() {
    let (_root, network, _credentials, fake) = dosi_project().await;
    let record = reply("\t\\\"\n".repeat(64 * 1024));
    assert_eq!(network.dosi_write(record.clone()).await.unwrap(), 1);
    {
        let items = fake.items.lock().unwrap();
        assert_eq!(items.len(), 1);
        let bytes = BASE64.decode(items[0]["body"].as_str().unwrap()).unwrap();
        assert!(bytes.len() > crate::protocol::PROJECT_ITEM_BYTES);
        assert!(bytes.len() <= crate::protocol::DOSI_MESSAGE_BYTES);
    }
    let log = network.dosi_read(0).await.unwrap();
    assert_eq!(log.entries.len(), 1);
    assert_eq!(log.entries[0].record, record);
}

#[tokio::test]
async fn a_second_dosi_quota_refusal_is_not_a_transport_retry() {
    let (_root, network, _, fake) = dosi_project().await;
    let full = json!({"error":"Full", "limit":"project-data", "most":131072});
    fake.refusals.lock().unwrap().extend([full.clone(), full]);
    let long = reply("\t\\\"\n".repeat(32 * 1024));
    let error = network.dosi_write(long).await.unwrap_err();
    assert!(error.never_taken());
    assert_eq!(fake.take_requests().len(), 2);
}

#[tokio::test]
async fn only_a_quota_refusal_can_shorten_a_dosi_reply_and_it_does_not_revoke_access() {
    use crate::dosi::{DosiBody, DosiRecord};
    let (_root, network, credentials, fake) = dosi_project().await;
    let full = json!({"error": "Full", "limit": "project-data", "most": 131072});
    fake.refusals.lock().unwrap().push_back(full.clone());
    let long = reply("東京🌊".repeat(16 * 1024));
    network.dosi_write(long.clone()).await.unwrap();
    let writes = fake.take_requests();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0], writes[1]);
    let saved = network.dosi_read(0).await.unwrap();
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
    assert!(network.dosi_write(begin).await.is_err());
    assert_eq!(fake.take_requests().len(), 1);
    assert_eq!(
        network.pinned_hidden(&credentials, Hidden::Dosi).unwrap(),
        Some(fake.project)
    );
    fake.refusals
        .lock()
        .unwrap()
        .push_back(json!({"error": "Access denied"}));
    assert!(network.dosi_write(long).await.is_err());
    assert_eq!(fake.take_requests().len(), 1);
    assert_eq!(
        network.pinned_hidden(&credentials, Hidden::Dosi).unwrap(),
        None
    );
}

#[cfg(feature = "host")]
#[tokio::test]
async fn dosi_keeps_its_records_and_instructions_in_its_own_project() {
    use crate::dosi::{DosiRecord, SharedInstructions, SharedMemory};
    let (_root, network, credentials, fake) = dosi_project().await;
    let project = fake.project;
    let begin = DosiRecord::Begin {
        conversation: Uuid::now_v7().to_string(),
    };
    assert_eq!(network.dosi_write(begin.clone()).await.unwrap(), 1);
    fake.add(Uuid::now_v7(), 1, &message("not for Dosi"));
    let brief = SharedInstructions {
        text: Some("Be brief.".into()),
    };
    network.dosi_save(brief.clone()).await.unwrap();
    let log = network.dosi_read(0).await.unwrap();
    assert_eq!(
        log.entries
            .iter()
            .map(|entry| (entry.sequence, entry.mine, &entry.record))
            .collect::<Vec<_>>(),
        [(1, true, &begin)]
    );
    assert_eq!(log.instructions, Some(brief));
    assert_eq!(log.sequence, 3);
    assert_eq!(
        log.devices.iter().collect::<Vec<_>>(),
        [&fake.keys.device_id]
    );

    let standard = SharedInstructions { text: None };
    network.dosi_save(standard.clone()).await.unwrap();
    let later = network.dosi_read(3).await.unwrap();
    assert_eq!(later.entries, Vec::new());
    assert_eq!((later.instructions, later.sequence), (Some(standard), 4));

    let memory = SharedMemory {
        text: Some("# Memory\n\nPrefers terse answers.".into()),
    };
    network.dosi_save_memory(memory.clone()).await.unwrap();
    let with_memory = network.dosi_read(4).await.unwrap();
    assert_eq!(
        (with_memory.memory, with_memory.sequence),
        (Some(memory), 5)
    );

    let earlier = Some(Uuid::now_v7());
    network
        .keep_project(dosi::RECORDS, &credentials, earlier)
        .unwrap();
    assert!(network.dosi_read(5).await.unwrap().reset);
    assert_eq!(network.dosi_read(0).await.unwrap().sequence, 5);
    assert!(!network.dosi_read(5).await.unwrap().reset);

    fake.items.lock().unwrap().truncate(1);
    assert!(network.dosi_read(5).await.unwrap().reset);

    let mut listed = json!({"dosi": Uuid::now_v7()});
    network.learn_hidden(&credentials, &mut listed).await;
    assert_eq!(
        network.inner.projects.lock().await.hidden[&Hidden::Dosi],
        project
    );
}

#[tokio::test]
async fn dosi_uses_no_project_that_someone_else_can_read() {
    use crate::dosi::DosiRecord;
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    let (_, friend) = person();
    let first = network.inner.projects.lock().await.projects[&project].states[&1].clone();
    let mut shared = first.state.clone();
    shared.version = 2;
    shared.previous_hash.clone_from(&first.hash);
    shared.members.insert(friend.user_id.clone(), friend);
    let second = state_signed(&shared, &fake.keys, Some(&first));
    {
        let mut cache = network.inner.projects.lock().await;
        cache.hidden.insert(Hidden::Dosi, project);
        if let Some(cached) = cache.projects.get_mut(&project) {
            cached.members_checked = Some(tokio::time::Instant::now());
            cached.states.insert(2, second);
        }
    }
    *network.inner.credentials.write().unwrap() = Some(credentials.clone());
    fake.add(Uuid::now_v7(), 1, &message("not for Dosi"));
    let begin = DosiRecord::Begin {
        conversation: Uuid::now_v7().to_string(),
    };
    assert!(matches!(
        network.dosi_write(begin).await,
        Err(Error::Invalid { .. })
    ));
    assert!(matches!(
        network.dosi_read(0).await,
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
    use super::super::tests::{compatible_server, scripted_backend, signed_in_at};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (_root, network, user) = signed_in_at(&address).await;
    let credentials = network.credentials().unwrap();
    *network.inner.projects.lock().await = ProjectCache {
        generation: credentials.generation,
        registered: Some(credentials.keys.device_id.clone()),
        ..ProjectCache::default()
    };
    let (without, with) = (Uuid::now_v7(), Uuid::now_v7());
    let other = Uuid::now_v7().to_string();
    let missing = (404, json!({"error": "Project keys are missing."}));
    let server = scripted_backend(
        listener,
        vec![
            compatible_server(),
            (
                200,
                json!({"challengeId": Uuid::now_v7(), "challengeBytes": BASE64.encode([7; 32])}),
            ),
            (200, json!({"session": "fixture-session"})),
            (
                200,
                json!({"projects": [{"id": without, "ownerUserId": user}, {"id": with, "ownerUserId": user}], "invitations": []}),
            ),
            missing.clone(),
            (200, json!({"members": [{"userId": user}]})),
            missing,
            (
                200,
                json!({"members": [{"userId": user}, {"userId": other}]}),
            ),
        ],
    );
    assert!(matches!(
        network.end_projects_with(&credentials, &other).await,
        Err(Error::Backend { status: 404, .. })
    ));
    let requests = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        requests[3..],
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
async fn key_refresh_includes_dosi_before_the_computer_has_read_the_conversation() {
    let (_root, network, credentials, fake) = fake_project().await;
    let project = fake.project;
    network.inner.projects.lock().await.projects.clear();
    let mut catalog = json!({"dosi": project, "projects": []});
    network.learn_hidden(&credentials, &mut catalog).await;
    let (listed, _) = BackendClient::listed_projects(&catalog).unwrap();
    assert!(listed.is_empty());
    let changed = BTreeSet::from([project]);
    for scope in [None, Some(&changed)] {
        assert_eq!(
            network.projects_to_refresh(listed.clone(), scope).await,
            changed
        );
    }
    let other = BTreeSet::from([Uuid::now_v7()]);
    assert!(
        network
            .projects_to_refresh(listed, Some(&other))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn owner_recovers_solo_project_only_when_every_prior_recipient_is_revoked() {
    use crate::identity::{
        device_cert::build_cert_for,
        keys::DeviceKeys,
        pins::{CertificateEnvelope, DeviceListEnvelope, IdentityBundle},
        signed_device_list::{DeviceListEntry, build_replacement_list},
    };

    let (old_keys, old_bundle) = person();
    let user = old_bundle.user_id.clone();
    let (project, mut cached, old_key) = signed_project(&old_keys, old_bundle.clone());
    let computer = cached.clone();
    cached.keys.clear();

    let new_keys = DeviceKeys::generate().unwrap();
    let now = identity::now_ms();
    let new_cert = build_cert_for(
        &user,
        &new_keys.device_id,
        "New Mac",
        new_keys.signing_public(),
        &old_keys.device_id,
        old_keys.signing_key(),
        now.saturating_sub(1_000),
        None,
    )
    .unwrap();
    let new_cert_env = CertificateEnvelope {
        certificate: BASE64.encode(&new_cert.body_bytes),
        certificate_signature: BASE64.encode(&new_cert.signature),
    };
    let old_entry = DeviceListEntry {
        device_id: old_keys.device_id.clone(),
        signer_device_id: old_keys.device_id.clone(),
    };
    let new_entry = DeviceListEntry {
        device_id: new_keys.device_id.clone(),
        signer_device_id: old_keys.device_id.clone(),
    };
    let both_list = build_replacement_list(
        &user,
        1,
        std::slice::from_ref(&old_entry),
        vec![old_entry.clone(), new_entry.clone()],
        &old_keys.device_id,
        old_keys.signing_key(),
        now.saturating_sub(500),
        None,
    )
    .unwrap();
    let revoked_list = build_replacement_list(
        &user,
        2,
        &[old_entry, new_entry.clone()],
        vec![new_entry],
        &new_keys.device_id,
        new_keys.signing_key(),
        now,
        None,
    )
    .unwrap();

    let storage = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: "http://127.0.0.1:1/".parse().unwrap(),
        issuer: "http://127.0.0.1:1".into(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: storage.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let credentials = Credentials {
        user_id: user.clone(),
        display_name: "You".to_owned(),
        token: Zeroizing::new("token".into()),
        keys: Arc::new(new_keys),
        enrolled: true,
        notice: None,
        generation: network.generation(),
        cancel: CancellationToken::new(),
    };

    let both_bundle = IdentityBundle {
        user_id: user.clone(),
        identity_incarnation_id: old_bundle.identity_incarnation_id,
        device_list: DeviceListEnvelope {
            body: BASE64.encode(&both_list.body_bytes),
            signature: BASE64.encode(&both_list.signature),
        },
        devices: vec![old_bundle.devices[0].clone(), new_cert_env.clone()],
        certificate_chain: vec![],
    };
    let mut lookups_active = Lookups {
        bundles: BTreeMap::from([(user.clone(), both_bundle)]),
        keys: BTreeMap::from([(
            user.clone(),
            vec![
                recipient_key(&old_keys, &user),
                recipient_key(&credentials.keys, &user),
            ],
        )]),
    };
    let stayed = network
        .recover_owner_project_state(&credentials, &cached, &mut lookups_active)
        .await
        .unwrap();
    assert!(
        stayed.is_none(),
        "must not reset epoch while an active recipient still holds epoch 1"
    );

    let mac = Credentials {
        keys: Arc::new(old_keys),
        ..credentials.clone()
    };
    let shared = network
        .next_project_state(&mac, project, &computer, None, None, &mut lookups_active)
        .await
        .unwrap()
        .unwrap();
    let wrapped = SignedState {
        version: 2,
        body: shared["body"].as_str().unwrap().to_owned(),
        signature: shared["signature"].as_str().unwrap().to_owned(),
    };
    let granted = project_crypto::verify_state(
        &wrapped,
        project,
        &user,
        &old_bundle.root().unwrap(),
        cached.states.get(&1),
    )
    .unwrap();
    let phone_key = project_crypto::unwrap(&granted.state, &user, &credentials.keys).unwrap();
    assert_eq!(phone_key.as_ref(), old_key.as_ref());

    let mut broken = granted.state;
    broken.epoch += 1;
    let (body, signature) =
        project_crypto::sign(project_crypto::STATE_DOMAIN, &mac.keys, &broken).unwrap();
    let broken = SignedState {
        version: 2,
        body,
        signature,
    };
    assert!(
        project_crypto::verify_state(
            &broken,
            project,
            &user,
            &old_bundle.root().unwrap(),
            cached.states.get(&1),
        )
        .is_err()
    );

    let revoked_bundle = IdentityBundle {
        user_id: user.clone(),
        identity_incarnation_id: old_bundle.identity_incarnation_id,
        device_list: DeviceListEnvelope {
            body: BASE64.encode(&revoked_list.body_bytes),
            signature: BASE64.encode(&revoked_list.signature),
        },
        devices: vec![new_cert_env],
        certificate_chain: vec![old_bundle.devices[0].clone()],
    };
    let mut lookups_revoked = Lookups {
        bundles: BTreeMap::from([(user.clone(), revoked_bundle)]),
        keys: BTreeMap::from([(user.clone(), vec![recipient_key(&credentials.keys, &user)])]),
    };
    let recovered = network
        .recover_owner_project_state(&credentials, &cached, &mut lookups_revoked)
        .await
        .unwrap()
        .expect("expected fresh epoch when every prior recipient is revoked");
    let signed = SignedState {
        version: 2,
        body: recovered["body"].as_str().unwrap().to_owned(),
        signature: recovered["signature"].as_str().unwrap().to_owned(),
    };
    let first = cached.states[&1].clone();
    let verified = project_crypto::verify_state(
        &signed,
        project,
        &user,
        &old_bundle.root().unwrap(),
        Some(&first),
    )
    .unwrap();
    assert_eq!(verified.state.version, 2);
    assert_eq!(verified.state.epoch, 2);
    assert!(verified.state.previous_key.is_none());
    let key = project_crypto::unwrap(&verified.state, &user, &credentials.keys).unwrap();
    cached.keys.insert(verified.state.epoch, key.clone());
    cached.states.insert(verified.state.version, verified);
    network.inner.projects.lock().await.generation = credentials.generation;
    let kept = network
        .remember_project(&credentials, project, cached)
        .await
        .unwrap();
    assert!(!kept.keys.contains_key(&1));
    let (_, epoch, writable) = network
        .inner
        .projects
        .lock()
        .await
        .writing_key(&credentials, project)
        .unwrap();
    assert_eq!(epoch, 2);
    assert_eq!(writable.as_ref(), key.as_ref());
}
