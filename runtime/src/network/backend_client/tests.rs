use super::*;
use crate::identity::friends::{Friend, FriendList, Head, SignedFriendList};

const REQUEST: &str = "11111111-1111-4111-8111-111111111111";

fn request() -> Value {
    json!({ "requestId": REQUEST })
}

pub(super) fn fixture() -> (tempfile::TempDir, BackendClient) {
    let root = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: reqwest::Url::parse("http://127.0.0.1:1/").unwrap(),
        issuer: "http://127.0.0.1:1".into(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: root.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    (root, network)
}

#[tokio::test]
async fn queued_command_never_becomes_a_new_account_request() {
    let (_root, network) = fixture();
    let guard = network.inner.operations.lock().await;
    let operation = network.execute("friends.refresh", request());
    tokio::pin!(operation);
    assert!(futures_util::poll!(&mut operation).is_pending());
    network.inner.generation.fetch_add(1, Ordering::AcqRel);
    drop(guard);
    assert!(matches!(operation.await, Err(Error::Stale)));
}

#[tokio::test]
async fn a_sign_in_without_a_network_keeps_the_saved_sign_in() {
    let (_root, network) = fixture();
    let saved = r#"{"access_token":"access","refresh_token":"refresh","expires_at":0}"#;
    network
        .inner
        .state
        .lock()
        .await
        .secrets
        .store("tokens", saved)
        .unwrap();
    let error = network
        .execute("auth.login.start", request())
        .await
        .unwrap_err();
    assert!(error.unanswered(), "{error}");
    assert!(network.inner.restore_pending.load(Ordering::Acquire));
    assert_eq!(
        network
            .inner
            .state
            .lock()
            .await
            .secrets
            .load("tokens")
            .unwrap()
            .unwrap()
            .as_str(),
        saved
    );
}

#[tokio::test]
async fn quit_retains_saved_signin_but_logout_removes_it() {
    let (_root, network) = fixture();
    network
        .inner
        .state
        .lock()
        .await
        .secrets
        .store("tokens", "saved-token")
        .unwrap();
    network.shutdown().await;
    assert_eq!(
        network
            .inner
            .state
            .lock()
            .await
            .secrets
            .load("tokens")
            .unwrap()
            .unwrap()
            .as_str(),
        "saved-token"
    );
    let (_root, network) = fixture();
    network
        .inner
        .state
        .lock()
        .await
        .secrets
        .store("tokens", "saved-token")
        .unwrap();
    network.execute("auth.logout", request()).await.unwrap();
    assert!(
        network
            .inner
            .state
            .lock()
            .await
            .secrets
            .load("tokens")
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn logout_cancels_credentials_without_deleting_device_identity() {
    let (_root, network) = fixture();
    let user = Uuid::now_v7().to_string();
    let credentials = {
        let state = network.inner.state.lock().await;
        Credentials {
            user_id: user.clone(),
            display_name: "You".to_owned(),
            handle: String::new(),
            token: Zeroizing::new("secret".into()),
            keys: Arc::new(DeviceKeys::load_or_create(&state.secrets, &user).unwrap()),
            enrolled: true,
            notice: None,
            generation: network.generation(),
            cancel: state.account_cancel.clone(),
        }
    };
    let device = credentials.keys.device_id.clone();
    *network.inner.credentials.write().unwrap() = Some(credentials.clone());
    network.execute("auth.logout", request()).await.unwrap();
    assert!(credentials.cancel.is_cancelled());
    assert!(network.check_credentials(&credentials).is_err());
    let restored =
        DeviceKeys::load_or_create(&network.inner.state.lock().await.secrets, &user).unwrap();
    assert_eq!(restored.device_id, device);
}

#[tokio::test]
async fn a_sign_out_does_not_wait_for_a_remote_terminal_that_waits_for_the_device_link() {
    let (_root, network, user) = signed_in_at("http://127.0.0.1:1").await;
    let id = Uuid::now_v7();
    let dto: SessionDto = serde_json::from_value(json!({
        "id":id,"incarnationId":Uuid::now_v7(),"name":"Terminal","ownerUserId":"friend","ownerName":"Friend",
        "hostDeviceId":"laptop","hostName":"Laptop","projectId":null,"projectName":null,"sharedWith":[user],
        "authorizationRevision":1,"hostOnline":true,"projectSequence":0,"hidden":false,"markedUnread":false
    }))
    .unwrap();
    network.inner.sessions.lock().unwrap().insert(id, dto);
    let connecting = tokio::spawn({
        let network = network.clone();
        async move { network.connect_remote(id).await.map(|_| ()) }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(network.inner.operations.try_lock().is_ok());
    tokio::time::timeout(
        Duration::from_secs(5),
        network.execute("auth.logout", request()),
    )
    .await
    .unwrap()
    .unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(1), connecting)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(ended, Err(Error::Stale)));
}

#[tokio::test]
async fn explicit_pending_device_removal_survives_restart_without_clearing_pins() {
    let (_root, network) = fixture();
    let user = Uuid::now_v7().to_string();
    let device = Uuid::now_v7().to_string();
    network.block_device(&user, &device).await.unwrap();
    let restored = BackendClient::new(network.inner.config.clone()).unwrap();
    assert!(
        restored
            .inner
            .state
            .lock()
            .await
            .blocked_devices
            .contains(&(user, device))
    );
}

#[cfg(feature = "host")]
#[tokio::test]
async fn failed_unpublish_retains_the_cleanup_obligation() {
    let (_root, network) = fixture();
    let id = Uuid::now_v7();
    let incarnation = Uuid::now_v7();
    let (requests, _) = mpsc::channel(4);
    let (_output_tx, output) = broadcast::channel(4);
    let publication = Arc::new(terminal_connections::Publication::new(
        LocalPublication {
            session_id: id,
            incarnation_id: incarnation,
            name: "test".into(),
            project_id: None,
            project_sequence: 0,
            shared_with: BTreeSet::new(),
            restored_from: None,
        },
        requests,
        output,
        tokio::sync::watch::channel(None).1,
        SessionDto {
            id,
            incarnation_id: incarnation,
            name: "test".into(),
            owner_user_id: Uuid::now_v7().to_string(),
            owner_name: "test".into(),
            host_device_id: Uuid::now_v7().to_string(),
            host_name: "test".into(),
            project_id: None,
            project_name: None,
            shared_with: vec![],
            authorization_revision: 1,
            host_online: true,
            status: None,
            project_sequence: 0,
            project_choice: None,
            hidden: false,
            close_request: None,
            restored_from: None,
            marked_unread: false,
        },
    ));
    network
        .inner
        .publications
        .lock()
        .await
        .insert(id, Arc::clone(&publication));
    publication.drained.cancel();
    for _ in 0..2 {
        assert!(
            tokio::time::timeout(Duration::from_secs(1), network.unpublish(id))
                .await
                .unwrap()
                .is_err()
        );
    }
    assert!(publication.cancel.is_cancelled());
    assert!(network.inner.publications.lock().await.contains_key(&id));
}

#[cfg(feature = "host")]
#[tokio::test]
async fn missing_publication_discards_pending_grants_before_reconciliation() {
    let (_root, network) = fixture();
    let id = Uuid::now_v7();
    let incarnation = Uuid::now_v7();
    let friend = Uuid::now_v7().to_string();
    let (requests, _) = mpsc::channel(4);
    let (_output, output) = broadcast::channel(4);
    let publication = Arc::new(terminal_connections::Publication::new(
        LocalPublication {
            session_id: id,
            incarnation_id: incarnation,
            name: "live shell".into(),
            project_id: Some(Uuid::now_v7()),
            project_sequence: 0,
            shared_with: BTreeSet::from([friend.clone()]),
            restored_from: None,
        },
        requests,
        output,
        tokio::sync::watch::channel(None).1,
        SessionDto {
            id,
            incarnation_id: incarnation,
            name: "live shell".into(),
            owner_user_id: Uuid::now_v7().to_string(),
            owner_name: "owner".into(),
            host_device_id: "host".into(),
            host_name: "host".into(),
            project_id: None,
            project_name: None,
            shared_with: vec![friend.clone()],
            authorization_revision: 4,
            host_online: false,
            status: None,
            project_sequence: 0,
            project_choice: None,
            hidden: false,
            close_request: None,
            restored_from: None,
            marked_unread: false,
        },
    ));
    *publication.pending_shares.lock().await = Some(BTreeSet::from([friend]));
    network
        .inner
        .publications
        .lock()
        .await
        .insert(id, Arc::clone(&publication));
    publication.clear_sharing().await;
    network.reconcile_shares().await.unwrap();
    let info = publication.info.read().await;
    assert!(info.shared_with.is_empty());
    assert!(info.project_id.is_none());
    assert_eq!(info.incarnation_id, incarnation);
    drop(info);
    assert!(publication.pending_shares.lock().await.is_none());
    assert!(!publication.cancel.is_cancelled());
}

#[test]
fn a_project_member_carries_the_count_of_its_terminals_that_wait_for_a_friendship() {
    let detail = json!({
        "members": [
            {"userId": "ana", "handle": "ana", "displayName": "Ana", "isOwner": true},
            {"userId": "ben", "handle": "ben", "displayName": "Ben", "isOwner": false},
        ],
        "friendOnly": [{"userId": "ben", "terminals": 2}],
    });
    let members: Vec<crate::protocol::ProjectMemberEntry> =
        serde_json::from_value(members_with_friend_only(&detail)).unwrap();
    assert_eq!(
        members
            .iter()
            .map(|member| (member.handle.as_str(), member.friend_only_terminals))
            .collect::<Vec<_>>(),
        [("ana", 0), ("ben", 2)]
    );
}

#[cfg(feature = "host")]
#[test]
fn the_people_of_a_project_never_become_the_host_s_own_choice() {
    let (id, incarnation, project) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let member = Uuid::now_v7().to_string();
    let mut info = LocalPublication {
        session_id: id,
        incarnation_id: incarnation,
        name: "shell".into(),
        project_id: Some(project),
        project_sequence: 5,
        shared_with: BTreeSet::new(),
        restored_from: None,
    };
    let mut dto = SessionDto {
        id,
        incarnation_id: incarnation,
        name: "shell".into(),
        owner_user_id: Uuid::now_v7().to_string(),
        owner_name: "owner".into(),
        host_device_id: "host".into(),
        host_name: "host".into(),
        project_id: Some(project),
        project_name: None,
        shared_with: vec![member.clone()],
        authorization_revision: 1,
        host_online: true,
        status: None,
        project_sequence: 5,
        project_choice: None,
        hidden: false,
        close_request: None,
        restored_from: None,
        marked_unread: false,
    };
    let (_, shown) = follow_sharing(&mut info, &dto, None);
    assert_eq!(shown, BTreeSet::from([member.clone()]));
    assert!(info.shared_with.is_empty());

    dto.project_id = None;
    let (_, shown) = follow_sharing(&mut info, &dto, Some((None, 5)));
    assert!(shown.is_empty());
    assert!(info.shared_with.is_empty());

    info.shared_with.insert(member);
    dto.shared_with.clear();
    let (removed, shown) = follow_sharing(&mut info, &dto, None);
    assert!(removed);
    assert!(shown.is_empty());
}

#[cfg(feature = "host")]
#[tokio::test]
async fn retiring_a_terminal_leaves_operations_free_while_its_host_drains() {
    let (_root, network) = fixture();
    let id = Uuid::now_v7();
    let incarnation = Uuid::now_v7();
    let (requests, _host) = mpsc::channel(1);
    let (_frames, output) = broadcast::channel(1);
    let dto: SessionDto = serde_json::from_value(json!({
        "id":id,"incarnationId":incarnation,"name":"Terminal","ownerUserId":"owner","ownerName":"Owner",
        "hostDeviceId":"device","hostName":"Host","projectId":null,"projectName":null,"sharedWith":[],
        "authorizationRevision":1,"hostOnline":true,"projectSequence":0,"hidden":false,"markedUnread":false
    }))
    .unwrap();
    let info = LocalPublication {
        session_id: id,
        incarnation_id: incarnation,
        name: "Terminal".into(),
        project_id: None,
        project_sequence: 0,
        shared_with: BTreeSet::new(),
        restored_from: None,
    };
    network.inner.publications.lock().await.insert(
        id,
        Arc::new(terminal_connections::Publication::new(
            info,
            requests,
            output,
            tokio::sync::watch::channel(None).1,
            dto,
        )),
    );
    let retirement = network.unpublish(id);
    tokio::pin!(retirement);
    assert!(futures_util::poll!(&mut retirement).is_pending());
    assert!(network.inner.operations.try_lock().is_ok());
}

const LINK_USER: &str = "11111111-1111-1111-1111-111111111111";

fn link_request(
    secret: &identity::link_code::LinkSecret,
    device: &str,
    signing: u8,
) -> enrollment::LinkRequest {
    use crate::identity::link_code::{LinkIdentity, LinkKey};
    let proof = LinkKey::derive(secret, &[4; 16])
        .unwrap()
        .request_proof(&LinkIdentity {
            user_id: LINK_USER,
            device_id: "laptop",
            label: "Laptop",
            signing_public_key: &[1; 1952],
        })
        .unwrap();
    serde_json::from_value(json!({
        "requestId": Uuid::now_v7(),
        "deviceId": device,
        "deviceLabel": "Laptop",
        "signingPublicKey": BASE64.encode([signing; 1952]),
        "nonce": BASE64.encode([4; 16]),
        "proof": BASE64.encode(proof),
        "expiresAt": "2026-10-04T12:00:00Z",
    }))
    .unwrap()
}

#[test]
fn a_typed_code_selects_only_the_request_with_the_keys_of_the_device_that_showed_it() {
    use crate::identity::link_code::LinkSecret;

    let code = LinkSecret::Typed("TAFX-E5HG-TN8E".into());
    let requests = [
        link_request(&code, "other", 1),
        link_request(&code, "laptop", 1),
    ];
    let found = enrollment::request_with_secret(LINK_USER, &requests, &code)
        .unwrap()
        .unwrap();
    assert_eq!(found.device_id, "laptop");
    for (request, typed) in [
        (link_request(&code, "laptop", 2), "TAFX-E5HG-TN8E"),
        (link_request(&code, "laptop", 1), "TAFX-E5HG-TN8F"),
    ] {
        let typed = LinkSecret::Typed(typed.into());
        assert!(
            enrollment::request_with_secret(LINK_USER, [&request], &typed)
                .unwrap()
                .is_none()
        );
    }
}

async fn approved_at(address: &str) -> (tempfile::TempDir, BackendClient, IdentityBundle) {
    let (keys, bundle) = crate::projects::crypto_tests::person();
    let root = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.to_owned(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: root.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    network
        .verify_bundle(&bundle, Some(bundle.root().unwrap()))
        .await
        .unwrap();
    let credentials = Credentials {
        user_id: bundle.user_id.clone(),
        display_name: "You".to_owned(),
        handle: String::new(),
        token: Zeroizing::new("token".into()),
        keys: Arc::new(keys),
        enrolled: true,
        notice: None,
        generation: network.generation(),
        cancel: network.inner.state.lock().await.account_cancel.clone(),
    };
    *network.inner.credentials.write().unwrap() = Some(credentials);
    (root, network, bundle)
}

fn received(events: &mut broadcast::Receiver<BackendEvent>) -> Vec<Value> {
    std::iter::from_fn(|| events.try_recv().ok())
        .map(|event| event.event)
        .collect()
}

fn asked(
    user: &str,
    device: &DeviceKeys,
    label: &str,
    secret: &identity::link_code::LinkSecret,
    nonce: u8,
) -> Value {
    use crate::identity::link_code::{LinkIdentity, LinkKey};
    let proof = LinkKey::derive(secret, &[nonce; 16])
        .unwrap()
        .request_proof(&LinkIdentity {
            user_id: user,
            device_id: &device.device_id,
            label,
            signing_public_key: device.signing_public(),
        })
        .unwrap();
    json!({
        "requestId": Uuid::now_v7(),
        "deviceId": device.device_id,
        "deviceLabel": label,
        "signingPublicKey": BASE64.encode(device.signing_public()),
        "nonce": BASE64.encode([nonce; 16]),
        "proof": BASE64.encode(proof),
    })
}

#[tokio::test]
async fn an_offer_approves_the_device_that_scanned_its_code_after_it_showed_its_own_and_no_other() {
    use crate::identity::link_code::{LinkKey, LinkSecret, scanned_link};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (_root, network, bundle) = approved_at(&address).await;
    let user = bundle.user_id.clone();
    let offered = network
        .execute("devices.link.offer", request())
        .await
        .unwrap();
    let link = offered.events[0]["text"].as_str().unwrap().to_owned();
    assert_eq!(offered.events[0]["qr"], json!(qr_code::rows(&link)));
    let secret = scanned_link(&link).unwrap().secret;

    let (phone, laptop) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let other = asked(&user, &laptop, "Laptop", &LinkSecret::scanned().unwrap(), 3);
    let own_code = LinkSecret::Typed("TAFX-E5HG-TN8E".into());
    let typed = asked(&user, &phone, "Phone", &own_code, 4);
    let mut scanned = asked(&user, &phone, "Phone", &secret, 5);
    scanned["requestId"] = typed["requestId"].clone();
    let identity = || (200, serde_json::to_value(&bundle).unwrap());
    let no_reset = || (404, json!({"error": "No reset."}));
    let mut replies = vec![compatible_server()];
    replies.extend(device_session_replies());
    replies.extend([
        (200, json!([other, typed])),
        (200, json!([other, typed])),
        identity(),
        no_reset(),
        (200, json!([other, typed])),
        (200, json!([other, typed])),
        (200, json!([other, scanned])),
        (200, json!([other, scanned])),
        identity(),
        (200, json!({})),
        identity(),
        identity(),
        no_reset(),
        (200, json!([other])),
    ]);
    let server = scripted_backend(listener, replies);
    let mut events = network.events();
    let offer = || async { network.inner.state.lock().await.offer.clone() };

    network.poll_offer(&offer().await.unwrap()).await.unwrap();
    network.poll_offer(&offer().await.unwrap()).await.unwrap();
    assert!(
        received(&mut events)
            .iter()
            .all(|event| event["type"] != "devices.link.offerResolved")
    );

    network.poll_offer(&offer().await.unwrap()).await.unwrap();
    assert!(offer().await.is_none());
    let after = received(&mut events);
    let resolved = after
        .iter()
        .find(|event| event["type"] == "devices.link.offerResolved")
        .unwrap();
    assert_eq!(resolved["outcome"], "approved");
    assert_eq!(resolved["deviceLabel"], "Phone");
    let waiting = after
        .iter()
        .find(|event| event["type"] == "devices.link.snapshot")
        .unwrap();
    assert_eq!(
        waiting["requests"],
        json!([{"requestId": other["requestId"], "deviceLabel": "Laptop"}])
    );

    let requests = server.await.unwrap();
    let approvals: Vec<_> = requests
        .iter()
        .filter_map(|request| request.strip_prefix("POST /api/devices/link/approve HTTP/1.1 "))
        .collect();
    assert_eq!(approvals.len(), 1);
    let approval: Value = serde_json::from_str(approvals[0]).unwrap();
    assert_eq!(approval["requestId"], scanned["requestId"]);
    let proof = BASE64
        .decode(approval["approvalProof"].as_str().unwrap())
        .unwrap();
    assert!(
        LinkKey::derive(&secret, &[5; 16])
            .unwrap()
            .proves_approval(&user, &phone.device_id, &bundle.root().unwrap(), &proof)
            .unwrap()
    );
}

#[tokio::test]
async fn an_approval_by_scan_reaches_the_person_also_when_reading_the_devices_after_it_fails() {
    use crate::identity::link_code::scanned_link;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (_root, network, bundle) = approved_at(&address).await;
    let offered = network
        .execute("devices.link.offer", request())
        .await
        .unwrap();
    let secret = scanned_link(offered.events[0]["text"].as_str().unwrap())
        .unwrap()
        .secret;
    let phone = DeviceKeys::generate().unwrap();
    let scanned = asked(&bundle.user_id, &phone, "Phone", &secret, 5);
    let busy = || (503, json!({"error": "Busy."}));
    let mut replies = vec![compatible_server()];
    replies.extend(device_session_replies());
    replies.extend([
        (200, json!([scanned])),
        (200, json!([scanned])),
        (200, serde_json::to_value(&bundle).unwrap()),
        (200, json!({})),
        busy(),
        busy(),
    ]);
    let server = scripted_backend(listener, replies);
    let mut events = network.events();
    let offer = network.inner.state.lock().await.offer.clone().unwrap();

    assert!(network.poll_offer(&offer).await.is_err());

    assert!(network.inner.state.lock().await.offer.is_none());
    assert!(received(&mut events).contains(
        &json!({"type": "devices.link.offerResolved", "outcome": "approved", "deviceLabel": "Phone"})
    ));
    let requests = server.await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.starts_with("POST /api/devices/link/approve "))
            .count(),
        1
    );
}

#[tokio::test]
async fn a_new_recovery_key_reaches_the_person_also_when_reading_the_devices_after_it_fails() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (_root, network, bundle) = approved_at(&address).await;
    let mut replies = vec![
        compatible_server(),
        (200, serde_json::to_value(&bundle).unwrap()),
    ];
    replies.extend(device_session_replies());
    replies.extend([(200, json!({})), (503, json!({"error": "Busy."}))]);
    let server = scripted_backend(listener, replies);

    let reply = network
        .execute("devices.recovery.create", request())
        .await
        .unwrap();

    assert!(
        reply
            .events
            .iter()
            .any(|event| event["type"] == "devices.result"
                && event["operation"] == "devices.recovery.create"
                && event["key"].as_str().is_some_and(|key| !key.is_empty()))
    );
    server.await.unwrap();
}

pub(super) fn scripted_backend(
    listener: tokio::net::TcpListener,
    replies: Vec<(u16, Value)>,
) -> tokio::task::JoinHandle<Vec<String>> {
    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
    tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, body) in replies {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = tokio::io::BufReader::new(stream);
            let mut head = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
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
            let mut written = vec![0; length];
            reader.read_exact(&mut written).await.unwrap();
            let line = head.lines().next().unwrap_or_default();
            requests.push(if written.is_empty() {
                line.to_owned()
            } else {
                format!("{line} {}", String::from_utf8_lossy(&written))
            });
            let body = if body.is_null() {
                String::new()
            } else {
                body.to_string()
            };
            let response = format!(
                "HTTP/1.1 {status} Reply\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            reader
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
            reader.get_mut().shutdown().await.unwrap();
        }
        requests
    })
}

pub(super) async fn signed_in_at(address: &str) -> (tempfile::TempDir, BackendClient, String) {
    let root = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.to_owned(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: root.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let user = Uuid::now_v7().to_string();
    let credentials = {
        let state = network.inner.state.lock().await;
        Credentials {
            user_id: user.clone(),
            display_name: "You".to_owned(),
            handle: String::new(),
            token: Zeroizing::new("token".into()),
            keys: Arc::new(DeviceKeys::load_or_create(&state.secrets, &user).unwrap()),
            enrolled: true,
            notice: None,
            generation: network.generation(),
            cancel: state.account_cancel.clone(),
        }
    };
    *network.inner.credentials.write().unwrap() = Some(credentials);
    (root, network, user)
}

pub(super) fn compatible_server() -> (u16, Value) {
    (200, crate::network::http::current_versions())
}

fn device_session_replies() -> [(u16, Value); 2] {
    [
        (
            200,
            json!({"challengeId": Uuid::now_v7(), "challengeBytes": BASE64.encode([7; 32])}),
        ),
        (200, json!({"session": "session"})),
    ]
}

async fn friends_kept_at(
    address: &str,
) -> (
    tempfile::TempDir,
    BackendClient,
    Credentials,
    IdentityBundle,
    [SignedFriendList; 2],
) {
    let (keys, bundle) = crate::projects::crypto_tests::person();
    let root = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.to_owned(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: root.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    network
        .verify_bundle(&bundle, Some(bundle.root().unwrap()))
        .await
        .unwrap();
    let key = keys.signing_key();
    let mut list = FriendList::new(&bundle.user_id);
    let (first, head) = list.sign(&Head::default(), &keys.device_id, key).unwrap();
    list.friends.insert(
        Uuid::now_v7().to_string(),
        Friend {
            handle: "bob".into(),
            root: None,
            verified: false,
        },
    );
    let (second, _) = list.sign(&head, &keys.device_id, key).unwrap();
    network
        .inner
        .state
        .lock()
        .await
        .friend_lists
        .put(&bundle.user_id, second.clone())
        .unwrap();
    let credentials = Credentials {
        user_id: bundle.user_id.clone(),
        display_name: "You".to_owned(),
        handle: String::new(),
        token: Zeroizing::new("token".into()),
        keys: Arc::new(keys),
        enrolled: true,
        notice: None,
        generation: network.generation(),
        cancel: CancellationToken::new(),
    };
    (root, network, credentials, bundle, [first, second])
}

#[tokio::test]
async fn a_phone_gives_its_push_token_and_takes_it_back_before_it_signs_out() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let mut replies = vec![compatible_server()];
    replies.extend(device_session_replies());
    replies.extend([
        (204, Value::Null),
        (
            404,
            json!({"error": "The requested resource is unavailable."}),
        ),
        (204, Value::Null),
    ]);
    let server = scripted_backend(listener, replies);
    let (_root, network, _user) = signed_in_at(&address).await;
    let token = "0f".repeat(32);
    network
        .execute(
            "push.register",
            json!({"requestId": REQUEST, "platform": "apns", "token": token, "environment": "production"}),
        )
        .await
        .unwrap();
    network.execute("push.unregister", request()).await.unwrap();
    network.execute("auth.logout", request()).await.unwrap();
    let requests = server.await.unwrap();
    let registered = requests[3]
        .strip_prefix("PUT /api/me/push-token HTTP/1.1 ")
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(registered).unwrap(),
        json!({"platform": "apns", "token": token, "environment": "production"})
    );
    assert_eq!(requests[4..], ["DELETE /api/me/push-token HTTP/1.1"; 2]);
}

#[tokio::test]
async fn a_device_refuses_a_friend_list_that_does_not_continue_its_own() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (_root, network, credentials, bundle, [first, kept]) = friends_kept_at(&address).await;
    let (mut other, head) = FriendList::read(&first, &credentials.user_id).unwrap();
    other.friends.insert(
        Uuid::now_v7().to_string(),
        Friend {
            handle: "mallory".into(),
            root: None,
            verified: false,
        },
    );
    let (fork, _) = other
        .sign(
            &head,
            &credentials.keys.device_id,
            credentials.keys.signing_key(),
        )
        .unwrap();
    let mut replies = vec![compatible_server()];
    replies.extend(device_session_replies());
    replies.extend([
        (200, json!({"revision": 2, "lists": [fork]})),
        (200, serde_json::to_value(&bundle).unwrap()),
    ]);
    let server = scripted_backend(listener, replies);
    assert!(matches!(
        network.sync_friends(&credentials).await,
        Err(Error::Trust(_))
    ));
    assert!(
        server
            .await
            .unwrap()
            .iter()
            .all(|request| !request.starts_with("PUT"))
    );
    assert_eq!(
        network
            .inner
            .state
            .lock()
            .await
            .friend_lists
            .signed(&credentials.user_id),
        Some(kept)
    );
}

#[tokio::test]
async fn an_app_below_the_server_range_asks_once_for_an_update() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let mut newer = crate::network::http::current_versions();
    newer["apiContractVersion"] = json!(crate::protocol::BACKEND_API_VERSION + 1);
    newer["oldestApiContractVersion"] = json!(crate::protocol::BACKEND_API_VERSION + 1);
    let server = scripted_backend(listener, vec![(200, newer.clone()), (200, newer)]);
    let (_root, network, _user) = signed_in_at(&address).await;
    let mut events = network.events();
    for _ in 0..2 {
        assert!(matches!(
            network.execute("friends.refresh", request()).await,
            Err(Error::UpdateRequired)
        ));
    }
    server.await.unwrap();
    let mut updates = 0;
    while let Ok(event) = events.try_recv() {
        if event.event["type"] == "system.updateRequired" {
            updates += 1;
        }
    }
    assert_eq!(updates, 1);
}

#[tokio::test]
async fn an_app_above_the_server_range_names_the_server() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let mut older = crate::network::http::current_versions();
    older["terminalConnectionProtocolVersion"] =
        json!(crate::protocol::TERMINAL_CONNECTION_VERSION - 1);
    older["oldestTerminalConnectionProtocolVersion"] =
        json!(crate::protocol::TERMINAL_CONNECTION_VERSION - 1);
    let server = scripted_backend(listener, vec![(200, older)]);
    let (_root, network, _user) = signed_in_at(&address).await;
    assert!(matches!(
        network.execute("friends.refresh", request()).await,
        Err(Error::ServerOutdated)
    ));
    server.await.unwrap();
}

async fn device_key_kept(network: &BackendClient, user: &str) -> bool {
    let secrets = network.inner.state.lock().await.secrets.clone();
    secrets.load(&format!("{user}.device")).unwrap().is_some()
}

#[tokio::test]
async fn a_deletion_confirmed_in_the_browser_ends_the_account_on_this_computer() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let page = format!(
        "{address}/protocol/openid-connect/auth?client_id=account-console&kc_action=delete_account"
    );
    let server = scripted_backend(
        listener,
        vec![
            compatible_server(),
            (200, json!({"id": "account", "deletionUri": page})),
            (410, json!({"error": "This Kodosi account was deleted."})),
        ],
    );
    let (_root, network, user) = signed_in_at(&address).await;
    let mut events = network.events();
    let reply = network
        .execute("auth.deleteAccount", request())
        .await
        .unwrap();
    assert_eq!(
        reply.events,
        vec![json!({"type":"auth.deletion_pending","requestId":REQUEST,"confirmationUri":page})]
    );
    assert!(reply.answered_later);
    assert!(device_key_kept(&network, &user).await);
    let (ended, answer) = tokio::time::timeout(Duration::from_secs(15), async {
        let mut ended = None;
        loop {
            let event = events.recv().await.unwrap().event;
            match event["type"].as_str() {
                Some("auth.required") => ended = Some(event),
                Some("auth.result") => return (ended, event),
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        ended,
        Some(json!({"type":"auth.required","reason":"accountDeleted"}))
    );
    assert_eq!(
        answer,
        json!({"type":"auth.result","requestId":REQUEST,"operation":"auth.deleteAccount"})
    );
    assert!(!device_key_kept(&network, &user).await);
    assert!(network.identity().is_none());
    assert_eq!(
        server.await.unwrap(),
        [
            "GET /health/ready HTTP/1.1",
            "GET /api/me HTTP/1.1",
            "GET /api/me HTTP/1.1"
        ]
    );
}

#[tokio::test]
async fn a_deletion_page_outside_the_sign_in_service_is_refused() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = scripted_backend(
        listener,
        vec![
            compatible_server(),
            (
                200,
                json!({"id": "account", "deletionUri": "https://elsewhere.example/protocol/openid-connect/auth?kc_action=delete_account"}),
            ),
        ],
    );
    let (_root, network, user) = signed_in_at(&address).await;
    let error = network
        .execute("auth.deleteAccount", request())
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Invalid { .. }), "{error}");
    assert!(device_key_kept(&network, &user).await);
    assert_eq!(server.await.unwrap().len(), 2);
}

#[tokio::test]
async fn an_app_sign_in_takes_only_the_answer_of_its_own_page() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let discovery = json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/auth"),
        "token_endpoint": format!("{address}/token"),
        "device_authorization_endpoint": format!("{address}/device"),
    });
    let server = scripted_backend(listener, vec![(200, discovery)]);
    let root = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.clone(),
        client_id: "kodosi-app".into(),
        scopes: vec![],
        data_root: root.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let reply = network
        .execute(
            "auth.login.start",
            json!({"type":"auth.login.start","requestId":REQUEST,"browser":"app"}),
        )
        .await
        .unwrap();
    assert_eq!(reply.events[0]["type"], "auth.browser");
    let page = reqwest::Url::parse(reply.events[0]["url"].as_str().unwrap()).unwrap();
    assert!(page.as_str().starts_with(&format!("{address}/auth?")));
    let value = |name: &str| {
        page.query_pairs()
            .find(|(key, _)| key == name)
            .unwrap()
            .1
            .into_owned()
    };
    assert_eq!(value("redirect_uri"), APP_REDIRECT);
    let finish = |answer: String| {
        network.execute(
            "auth.login.finish",
            json!({"type":"auth.login.finish","requestId":REQUEST,"url":answer}),
        )
    };
    assert!(
        finish(format!("{APP_REDIRECT}?state=other&code=c"))
            .await
            .is_err()
    );
    network
        .execute("auth.login.cancel", request())
        .await
        .unwrap();
    let right = format!("{APP_REDIRECT}?state={}&code=c", value("state"));
    assert!(finish(right).await.is_err());
    assert_eq!(server.await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_sign_in_that_the_owner_did_not_allow_ends_without_an_error_to_show() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = scripted_backend(
        listener,
        vec![
            compatible_server(),
            (200, json!({"id":"intruder","handle":"intruder"})),
        ],
    );
    let root = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.clone(),
        client_id: "kodosi-app".into(),
        scopes: vec![],
        data_root: root.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let mut sign_ins = network.hear_sign_ins();
    let mut events = network.events();
    let tokens = Tokens {
        access_token: "token".into(),
        refresh_token: None,
        expires_at: 0,
    };
    let login = tokio::spawn({
        let network = network.clone();
        async move {
            let generation = network.generation();
            network
                .complete_login(
                    std::future::ready(Ok(tokens)),
                    CancellationToken::new(),
                    generation,
                    REQUEST.to_owned(),
                )
                .await;
        }
    });
    let asked = sign_ins.recv().await.unwrap();
    assert_eq!(
        (asked.user_id.as_str(), asked.handle.as_str()),
        ("intruder", "intruder")
    );
    asked
        .reply
        .send(Err(Error::NotAllowed(text!(
            "You did not allow this in Kodosi."
        ))))
        .unwrap();
    login.await.unwrap();
    let mut answer = events.recv().await.unwrap().event;
    crate::text::render(&mut answer, crate::text::Language::English);
    assert_eq!(
        answer,
        json!({"type":"auth.error","requestId":REQUEST,"operation":"auth.login.start",
            "message":"You did not allow this in Kodosi.","refused":true})
    );
    assert!(network.identity().is_none(), "the account never signed in");
    assert_eq!(server.await.unwrap().len(), 2);
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_stranger_who_tries_again_and_again_makes_this_device_fetch_the_friend_list_once() {
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            let mut reader = tokio::io::BufReader::new(stream);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
            }
            drop(
                reader
                    .into_inner()
                    .write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .await,
            );
        }
    });
    let root = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.clone(),
        client_id: "kodosi-app".into(),
        scopes: vec![],
        data_root: root.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    network.assume_identity(Identity {
        user_id: "owner".into(),
        device_id: "laptop".into(),
        display_name: "Owner".into(),
        enrolled: true,
    });
    network.sign_friends(&["friend"]).await;
    let credentials = network.credentials().unwrap();
    for _ in 0..5 {
        assert!(!network.signed_friend(&credentials, "stranger").await);
    }
    assert_eq!(
        asked.load(Ordering::SeqCst),
        1,
        "tries within a short while ask the server once"
    );
    network.sign_friends(&["friend", "stranger"]).await;
    assert!(
        network.signed_friend(&credentials, "stranger").await,
        "a friend whom the kept list has gets in at once"
    );
    assert!(!network.signed_friend(&credentials, "newcomer").await);
    assert_eq!(
        asked.load(Ordering::SeqCst),
        2,
        "the first try of another person still asks the server"
    );
}

#[tokio::test]
async fn a_renewed_sign_in_that_cannot_be_saved_is_used_and_saved_later() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let discovery = json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/authorize"),
        "token_endpoint": format!("{address}/token"),
        "device_authorization_endpoint": format!("{address}/device"),
    });
    let renewed = json!({
        "access_token": "renewed",
        "refresh_token": "next",
        "token_type": "Bearer",
        "expires_in": 900,
    });
    let server = scripted_backend(listener, vec![(200, discovery), (200, renewed)]);
    let (root, network, _user) = signed_in_at(&address).await;
    network.inner.state.lock().await.tokens = Some(Tokens {
        access_token: "old".into(),
        refresh_token: Some("refresh".into()),
        expires_at: 0,
    });
    let saved = root.path().join("secrets/kodosi.tokens");
    std::fs::create_dir_all(&saved).unwrap();

    network.renew_token().await.unwrap();
    server.await.unwrap();
    assert_eq!(network.credentials().unwrap().token.as_str(), "renewed");
    assert!(network.inner.state.lock().await.unsaved_tokens);

    std::fs::remove_dir(&saved).unwrap();
    network.renew_token().await.unwrap();
    assert!(!network.inner.state.lock().await.unsaved_tokens);
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&saved).unwrap()).unwrap();
    assert_eq!(stored["access_token"], "renewed");
    assert_eq!(stored["refresh_token"], "next");
}

#[tokio::test]
async fn the_device_link_connects_with_a_renewed_sign_in() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let discovery = json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/authorize"),
        "token_endpoint": format!("{address}/token"),
        "device_authorization_endpoint": format!("{address}/device"),
    });
    let renewed = json!({
        "access_token": "renewed",
        "refresh_token": "next",
        "token_type": "Bearer",
        "expires_in": 900,
    });
    let server = scripted_backend(listener, vec![(200, discovery), (200, renewed)]);
    let (_root, network, _user) = signed_in_at(&address).await;
    network.inner.state.lock().await.tokens = Some(Tokens {
        access_token: "token".into(),
        refresh_token: Some("refresh".into()),
        expires_at: 0,
    });
    let admitted = network.credentials().unwrap();

    let ended =
        Box::pin(network.notification_connection(&admitted, &CancellationToken::new())).await;
    assert!(ended.is_err());
    assert_eq!(network.credentials().unwrap().token.as_str(), "renewed");
    let requests = server.await.unwrap();
    assert!(requests[1].starts_with("POST /token "), "{requests:?}");
}

#[tokio::test]
async fn a_damaged_saved_sign_in_ends_so_a_new_sign_in_can_start() {
    let (_root, network) = fixture();
    let secrets = network.inner.state.lock().await.secrets.clone();
    secrets.store("tokens", "not a sign-in").unwrap();
    network.inner.restore_pending.store(true, Ordering::Release);
    let mut events = network.events();
    let error = network
        .execute("auth.login.start", request())
        .await
        .unwrap_err();
    assert!(error.unanswered(), "{error}");
    assert!(secrets.load("tokens").unwrap().is_none());
    assert!(!network.inner.restore_pending.load(Ordering::Acquire));
    let auth: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|event| event.event)
        .filter(|event| event["type"] == "auth.required" || event["type"] == "auth.restoring")
        .collect();
    assert_eq!(auth, [json!({"type":"auth.required","reason":"expired"})]);
}

#[tokio::test]
async fn a_device_uploads_its_kept_friend_list_only_to_a_server_without_one() {
    use crate::identity::friends::{FriendList, Head};
    for (stored, uploads) in [
        ((404, json!({"error": "No friend list."})), true),
        ((200, json!({"revision": 1, "lists": []})), false),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (_root, network, user) = signed_in_at(&address).await;
        let credentials = network.credentials().unwrap();
        let key = credentials.keys.signing_key();
        let mut list = FriendList::new(&user);
        let (_, first) = list
            .sign(&Head::default(), &credentials.keys.device_id, key)
            .unwrap();
        let (kept, _) = list.sign(&first, &credentials.keys.device_id, key).unwrap();
        network
            .inner
            .state
            .lock()
            .await
            .friend_lists
            .put(&user, kept)
            .unwrap();
        let mut replies = vec![
            compatible_server(),
            (
                200,
                json!({"challengeId": Uuid::now_v7(), "challengeBytes": BASE64.encode([7; 32])}),
            ),
            (200, json!({"session": "fixture-session"})),
            stored,
        ];
        if uploads {
            replies.push((204, Value::Null));
        }
        let server = scripted_backend(listener, replies);
        let synced = network.sync_friends(&credentials).await;
        let requests = tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();
        if uploads {
            assert_eq!(synced.unwrap().1.revision, 3);
            assert!(
                requests
                    .last()
                    .unwrap()
                    .starts_with("PUT /api/me/friend-list HTTP/1.1")
            );
        } else {
            assert!(
                matches!(synced, Err(Error::Trust(_))),
                "the server is behind this device"
            );
            assert!(
                requests
                    .last()
                    .unwrap()
                    .starts_with("GET /api/me/friend-list?after=1 HTTP/1.1")
            );
        }
    }
}
