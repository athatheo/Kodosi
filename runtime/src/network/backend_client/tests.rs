use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::Value;

#[cfg(feature = "host")]
use super::publications::follow_sharing;
use super::*;
#[cfg(feature = "host")]
use crate::network::fake_backend::{listed, publication};
use crate::{
    identity::{
        self,
        friends::{Friend, FriendList, Head, SignedFriendList},
        keys::DeviceKeys,
        oidc::{APP_REDIRECT, Tokens},
        pins::tests::started,
        qr_code,
    },
    network::{
        AccountNews, Answered, BackendReply,
        fake_backend::{Script, admits, client, serve},
    },
    protocol::Reply,
};

const REQUEST: &str = "11111111-1111-4111-8111-111111111111";

impl BackendClient {
    /// Does a command as an app sends it.
    async fn command(&self, kind: &str, mut fields: Value) -> Result<BackendReply> {
        fields["type"] = json!(kind);
        fields["requestId"] = json!(REQUEST);
        self.execute(&serde_json::from_value(fields).unwrap(), None)
            .await
    }
}

/// What the engine was told until now.
pub(super) fn heard(events: &mut mpsc::UnboundedReceiver<BackendEvent>) -> Vec<NetworkEvent> {
    let told = std::iter::from_fn(|| events.try_recv().ok());
    told.map(|told| told.event).collect()
}

pub(super) fn fixture() -> (tempfile::TempDir, BackendClient) {
    client("http://127.0.0.1:1")
}

#[tokio::test]
async fn queued_command_never_becomes_a_new_account_request() {
    let (_root, network) = fixture();
    let guard = network.inner.operations.write().await;
    let operation = network.command("friends.refresh", json!({}));
    tokio::pin!(operation);
    assert!(futures_util::poll!(&mut operation).is_pending());
    network.logout().await.unwrap();
    drop(guard);
    assert!(matches!(operation.await, Err(Error::Stale)));
}

#[tokio::test]
async fn a_sign_in_without_a_network_keeps_the_saved_sign_in() {
    let (_root, network) = fixture();
    let saved = r#"{"access_token":"access","refresh_token":"refresh","expires_at":0}"#;
    network.inner.secrets.store("tokens", saved).unwrap();
    let error = network
        .command("auth.login.start", json!({}))
        .await
        .unwrap_err();
    assert!(error.unanswered(), "{error}");
    assert!(matches!(
        network.saved_sign_in(),
        SavedSignIn::Waits(Some(Waits::Offline))
    ));
    assert_eq!(
        network
            .inner
            .secrets
            .load("tokens")
            .unwrap()
            .unwrap()
            .as_str(),
        saved
    );
}

#[tokio::test]
async fn a_saved_sign_in_that_the_server_refuses_is_renewed_and_never_blocks_a_new_one() {
    let server = Script::start().await;
    let address = &server.address;
    let discovery = json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/auth"),
        "token_endpoint": format!("{address}/token"),
        "device_authorization_endpoint": format!("{address}/device"),
    });
    let renewed =
        json!({"access_token":"new","refresh_token":"next","expires_in":600,"token_type":"Bearer"});
    let refused = || (401, json!({}));
    let (_root, network) = client(address);
    let saved = json!({"access_token":"old","refresh_token":"refresh","expires_at":crate::clock::now_ms() + 600_000});
    network
        .inner
        .secrets
        .run(CancellationToken::new(), move |store| {
            store.store("tokens", &saved.to_string())
        })
        .await
        .unwrap();
    server.answers([
        refused(),
        (200, discovery),
        (200, renewed.clone()),
        refused(),
    ]);
    let account = network.account();
    account.state().saved = SavedSignIn::Waits(None);
    assert!(network.restore_saved(&account).await.is_err());
    let asked = server.asked();
    assert_eq!(asked[0], "GET /api/me");
    assert!(asked[2].starts_with("POST /token ") && asked[2].contains("refresh_token=refresh"));
    assert_eq!(asked[3], "GET /api/me");

    server.answers([refused(), (200, renewed), refused()]);
    let mut events = network.events();
    network
        .command("auth.login.start", json!({"browser":"app"}))
        .await
        .unwrap();
    assert!(matches!(
        heard(&mut events)[..],
        [
            ..,
            NetworkEvent::Account(AccountNews::Page { code: None, .. })
        ]
    ));
}

#[tokio::test]
async fn quit_retains_saved_signin_but_logout_removes_it() {
    let (_root, network) = fixture();
    network
        .inner
        .secrets
        .store("tokens", "saved-token")
        .unwrap();
    network.shutdown().await;
    assert_eq!(
        network
            .inner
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
        .secrets
        .store("tokens", "saved-token")
        .unwrap();
    network.command("auth.logout", json!({})).await.unwrap();
    assert!(network.inner.secrets.load("tokens").unwrap().is_none());
}

#[tokio::test]
async fn logout_cancels_credentials_without_deleting_device_identity() {
    let (_root, network) = fixture();
    let user = Uuid::now_v7().to_string();
    let keys = DeviceKeys::load_or_create(&network.inner.secrets, &user).unwrap();
    let credentials = network.sign_in_as(&user, keys);
    let device = credentials.keys.device_id.clone();
    network.command("auth.logout", json!({})).await.unwrap();
    assert!(matches!(credentials.check(), Err(Error::Stale)));
    assert!(matches!(
        credentials.account.pass.renew(Some("token")).await,
        Err(Error::Stale)
    ));
    assert!(network.person().is_none());
    let restored = DeviceKeys::load_or_create(&network.inner.secrets, &user).unwrap();
    assert_eq!(restored.device_id, device);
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
            .kept
            .lock()
            .await
            .blocked_devices
            .contains(&(user, device))
    );
}

#[cfg(feature = "host")]
#[tokio::test]
async fn missing_publication_discards_pending_grants_before_reconciliation() {
    let (_root, network) = fixture();
    let (publication, _host) = publication(
        &listed("owner", "host", Some(Uuid::now_v7()), &["friend"]),
        &["friend"],
    );
    let publication = Arc::new(publication);
    let id = publication.sharing.read().await.local.session_id;
    *publication.pending_revocations.lock().await = true;
    let kept = Arc::clone(&publication);
    network.account().state().publications.insert(id, kept);
    publication.clear_sharing().await;
    network.reconcile_shares().await.unwrap();
    let info = &publication.sharing.read().await.local;
    assert!(info.shared_with.is_empty() && info.project_id.is_none());
    assert!(!*publication.pending_revocations.lock().await);
    assert!(!publication.cancel.is_cancelled());
}

#[cfg(feature = "host")]
#[tokio::test]
async fn the_people_of_a_project_never_become_the_host_s_own_choice() {
    let project = listed("owner", "host", Some(Uuid::now_v7()), &["member"]);
    let (publication, _host) = publication(&project, &[]);
    let mut sharing = publication.sharing.write().await;
    let follow = |sharing: &mut terminal_connections::Sharing, change| {
        follow_sharing(&mut sharing.local, &sharing.reported, change)
    };
    assert!(!follow(&mut sharing, None));
    assert_eq!(sharing.shown(), BTreeSet::from(["member".to_owned()]));
    assert!(sharing.local.shared_with.is_empty());

    sharing.reported.project_id = None;
    assert!(!follow(&mut sharing, Some((None, 1))));
    assert!(sharing.shown().is_empty());
    assert!(sharing.local.shared_with.is_empty());

    sharing.local.shared_with.insert("member".to_owned());
    sharing.reported.shared_with.clear();
    assert!(follow(&mut sharing, None));
    assert!(sharing.shown().is_empty());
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

async fn approved_at(
    address: &str,
) -> (
    tempfile::TempDir,
    BackendClient,
    Credentials,
    IdentityBundle,
) {
    let (keys, bundle) = crate::projects::crypto::tests::person();
    let (root, network) = client(address);
    network
        .verify_bundle(&bundle, Some(bundle.root().unwrap()))
        .await
        .unwrap();
    let credentials = network.sign_in_as(&bundle.user_id, keys);
    (root, network, credentials, bundle)
}

fn received(events: &mut mpsc::UnboundedReceiver<BackendEvent>) -> Vec<Value> {
    heard(events).iter().map(NetworkEvent::told).collect()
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

    let server = Script::start().await;
    let (_root, network, _, bundle) = approved_at(&server.address).await;
    let user = bundle.user_id.clone();
    let offered = network
        .command("devices.link.offer", json!({}))
        .await
        .unwrap();
    let Answered::With(Reply::DeviceOffer { text: link, qr }) = offered.answer else {
        panic!("no code to show");
    };
    assert_eq!(qr, qr_code::rows(&link));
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
    server.answers([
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
    let mut events = network.events();
    let offer = || network.account().state().offer.clone();

    network.poll_offer(&offer().unwrap()).await.unwrap();
    network.poll_offer(&offer().unwrap()).await.unwrap();
    assert!(
        received(&mut events)
            .iter()
            .all(|event| event["type"] != "devices.link.offerResolved")
    );

    network.poll_offer(&offer().unwrap()).await.unwrap();
    assert!(offer().is_none());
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

    let requests = server.asked();
    let approvals: Vec<_> = requests
        .iter()
        .filter_map(|request| request.strip_prefix("POST /api/devices/link/approve "))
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
async fn a_new_recovery_key_reaches_the_person_also_when_reading_the_devices_after_it_fails() {
    let server = Script::start().await;
    let (_root, network, _, bundle) = approved_at(&server.address).await;
    server.answers([
        (200, serde_json::to_value(&bundle).unwrap()),
        (200, json!({})),
        (503, json!({"error": "Busy."})),
    ]);

    let reply = network
        .command("devices.recovery.create", json!({}))
        .await
        .unwrap();

    assert!(matches!(reply.answer, Answered::With(Reply::RecoveryKey { key }) if !key.is_empty()));
    assert_eq!(server.asked().len(), 3);
}

pub(super) async fn signed_in_at(address: &str) -> (tempfile::TempDir, BackendClient, String) {
    let (root, network) = client(address);
    let user = Uuid::now_v7().to_string();
    let keys = DeviceKeys::load_or_create(&network.inner.secrets, &user).unwrap();
    network.sign_in_as(&user, keys);
    (root, network, user)
}

/// The server takes the first device of a new account, and its answer gets lost.
#[tokio::test]
async fn a_device_that_heard_no_answer_when_it_began_the_account_is_in_it() {
    let server = Script::start().await;
    let (_root, network, user) = signed_in_at(&server.address).await;
    let own = network.credentials().unwrap().keys;
    let begun_by = |device: &DeviceKeys| {
        let bundle = started(&user, device, crate::clock::now_ms(), None);
        (200, serde_json::to_value(bundle).unwrap())
    };
    let foreign = DeviceKeys::generate().unwrap();
    server.answers([begun_by(&foreign), begun_by(&own)]);

    assert!(!network.settle_enrollment().await.unwrap());
    assert!(!network.pins().unwrap().contains(&user));
    assert!(network.settle_enrollment().await.unwrap());
    assert!(network.credentials().unwrap().enrolled);
    assert_eq!(server.asked().len(), 2);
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
    let (root, network, credentials, bundle) = approved_at(address).await;
    let (device, key) = (&credentials.keys.device_id, credentials.keys.signing_key());
    let mut list = FriendList::new(&bundle.user_id);
    let (first, head) = list.sign(&Head::default(), device, key).unwrap();
    list.friends.insert(
        Uuid::now_v7().to_string(),
        Friend {
            handle: "bob".into(),
            root: None,
            verified: false,
        },
    );
    let (second, _) = list.sign(&head, device, key).unwrap();
    network
        .inner
        .kept
        .lock()
        .await
        .friend_lists
        .put(&bundle.user_id, second.clone())
        .unwrap();
    (root, network, credentials, bundle, [first, second])
}

#[tokio::test]
async fn a_phone_gives_its_push_token_and_takes_it_back_before_it_signs_out() {
    let server = Script::start().await;
    let gone = json!({"error": "The requested resource is unavailable."});
    server.answers([(204, Value::Null), (404, gone), (204, Value::Null)]);
    let (_root, network, _user) = signed_in_at(&server.address).await;
    let token = "0f".repeat(32);
    network
        .command(
            "push.register",
            json!({"platform": "apns", "token": token, "environment": "production"}),
        )
        .await
        .unwrap();
    network.command("push.unregister", json!({})).await.unwrap();
    network.command("auth.logout", json!({})).await.unwrap();
    let requests = server.asked();
    let registered = requests[0].strip_prefix("PUT /api/me/push-token ").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(registered).unwrap(),
        json!({"platform": "apns", "token": token, "environment": "production"})
    );
    assert_eq!(requests[1..], ["DELETE /api/me/push-token"; 2]);
}

#[tokio::test]
async fn a_device_refuses_a_friend_list_that_does_not_continue_its_own_or_that_a_friend_signed() {
    let server = Script::start().await;
    let (_root, network, credentials, bundle, [first, kept]) =
        friends_kept_at(&server.address).await;
    let (friend_keys, friend) = crate::projects::crypto::tests::person();
    network
        .verify_bundle(&friend, Some(friend.root().unwrap()))
        .await
        .unwrap();
    let changed = |on: &SignedFriendList, by: &DeviceKeys| {
        let (mut list, head) = FriendList::read(on, &credentials.user_id).unwrap();
        list.friends.insert(
            Uuid::now_v7().to_string(),
            Friend {
                handle: "mallory".into(),
                root: None,
                verified: false,
            },
        );
        let signed = list.sign(&head, &by.device_id, by.signing_key());
        signed.unwrap().0
    };
    let fork = changed(&first, &credentials.keys);
    let forged = changed(&kept, &friend_keys);
    for (revision, list, named_as_own) in [(2, fork, &bundle), (3, forged, &friend)] {
        server.answers([
            (200, json!({"revision": revision, "lists": [list]})),
            (200, serde_json::to_value(named_as_own).unwrap()),
        ]);
        assert!(matches!(
            network.sync_friends(&credentials).await,
            Err(Error::Trust(_))
        ));
        assert!(!server.asked().iter().any(|line| line.starts_with("PUT")));
        let on_disk = network.inner.kept.lock().await;
        assert_eq!(
            on_disk.friend_lists.signed(&credentials.user_id).as_ref(),
            Some(&kept)
        );
    }
}

#[tokio::test]
async fn an_app_below_the_server_range_asks_once_for_an_update() {
    let mut newer = crate::network::http::current_versions();
    newer["apiContractVersion"] = json!(crate::limits::BACKEND_API_VERSION + 1);
    newer["oldestApiContractVersion"] = json!(crate::limits::BACKEND_API_VERSION + 1);
    let address = serve(move |_| (200, newer.clone())).await;
    let (_root, network, _user) = signed_in_at(&address).await;
    let mut events = network.events();
    for _ in 0..2 {
        assert!(matches!(
            network.command("friends.refresh", json!({})).await,
            Err(Error::UpdateRequired)
        ));
    }
    let told = received(&mut events);
    let updates = told
        .iter()
        .filter(|event| event["type"] == "system.updateRequired");
    assert_eq!(updates.count(), 1);
}

async fn device_key_kept(network: &BackendClient, user: &str) -> bool {
    let secrets = network.inner.secrets.clone();
    secrets.load(&format!("{user}.device")).unwrap().is_some()
}

#[tokio::test]
async fn a_deletion_confirmed_in_the_browser_ends_the_account_on_this_computer() {
    let server = Script::start().await;
    let page = format!(
        "{}/protocol/openid-connect/auth?client_id=account-console&kc_action=delete_account",
        server.address
    );
    server.answers([
        (200, json!({"id": "account", "deletionUri": page})),
        (410, json!({"error": "This Kodosi account was deleted."})),
    ]);
    let (_root, network, user) = signed_in_at(&server.address).await;
    let mut events = network.events();
    let reply = network
        .command("auth.deleteAccount", json!({}))
        .await
        .unwrap();
    assert!(matches!(
        &events.recv().await.unwrap().event,
        NetworkEvent::Account(AccountNews::DeletionPage(shown)) if *shown == page
    ));
    assert!(matches!(reply.answer, Answered::Later));
    assert!(device_key_kept(&network, &user).await);
    let answer = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let event = events.recv().await.unwrap().event;
            if event.told()["type"] == "command.done" {
                return event.told();
            }
        }
    })
    .await
    .unwrap();
    network.look_after_sign_in().await.unwrap();
    assert_eq!(
        answer,
        json!({"type":"command.done","requestId":REQUEST,"operation":"auth.deleteAccount"})
    );
    assert!(!device_key_kept(&network, &user).await);
    assert!(network.identity().is_none());
    let ended = network.ended().unwrap();
    assert_eq!((ended.over, ended.user), (Over::Deleted, Some(user)));
    assert_eq!(server.asked(), ["GET /api/me"; 2]);
}

#[tokio::test]
async fn a_deletion_page_outside_the_sign_in_service_is_refused() {
    let server = Script::start().await;
    let elsewhere =
        "https://elsewhere.example/protocol/openid-connect/auth?kc_action=delete_account";
    server.answers([(200, json!({"id": "account", "deletionUri": elsewhere}))]);
    let (_root, network, user) = signed_in_at(&server.address).await;
    let error = network
        .command("auth.deleteAccount", json!({}))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Invalid { .. }), "{error}");
    assert!(device_key_kept(&network, &user).await);
    assert_eq!(server.asked().len(), 1);
}

#[tokio::test]
async fn cancel_during_discovery_cannot_leave_a_new_login_running() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (_root, network) = client(&format!("http://{}", listener.local_addr().unwrap()));
    let start = network.command("auth.login.start", json!({"browser":"app"}));
    tokio::pin!(start);
    let (_socket, _) = tokio::select! {
        result = &mut start => panic!("unexpected discovery result: {result:?}"),
        accepted = listener.accept() => accepted.unwrap(),
    };
    let cancel = network.command("auth.login.cancel", json!({}));
    tokio::pin!(cancel);
    assert!(futures_util::poll!(&mut cancel).is_pending());
    let std::task::Poll::Ready(Err(answer)) = futures_util::poll!(&mut start) else {
        panic!("the cancelled sign-in still waits");
    };
    assert_eq!(answer.to_string(), "The sign-in was cancelled.");
    cancel.await.unwrap();
    assert!(network.signing_in().page.is_none());
}

#[tokio::test]
async fn cancel_during_redemption_drops_the_outstanding_request() {
    let (_root, network) = fixture();
    let cancel = CancellationToken::new();
    let mut events = network.events();
    let login = network.complete_login(
        network.account(),
        std::future::pending(),
        cancel.clone(),
        REQUEST.to_owned(),
    );
    tokio::pin!(login);
    assert!(futures_util::poll!(&mut login).is_pending());
    cancel.cancel();
    assert!(futures_util::poll!(&mut login).is_ready());
    assert_eq!(received(&mut events)[0]["type"], "command.error");
    assert!(network.identity().is_none());
}

#[tokio::test]
async fn an_app_sign_in_takes_only_the_answer_of_its_own_page() {
    let server = Script::start().await;
    let address = &server.address;
    let discovery = json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/auth"),
        "token_endpoint": format!("{address}/token"),
        "device_authorization_endpoint": format!("{address}/device"),
    });
    server.answers([(200, discovery)]);
    let (_root, network) = client(address);
    let mut events = network.events();
    network
        .command("auth.login.start", json!({"browser":"app"}))
        .await
        .unwrap();
    let heard = heard(&mut events);
    let Some(NetworkEvent::Account(AccountNews::Page { address: page, .. })) = heard.last() else {
        panic!("no page to show");
    };
    let page = reqwest::Url::parse(page).unwrap();
    assert!(page.as_str().starts_with(&format!("{address}/auth?")));
    let value = |name: &str| {
        page.query_pairs()
            .find(|(key, _)| key == name)
            .unwrap()
            .1
            .into_owned()
    };
    assert_eq!(value("redirect_uri"), APP_REDIRECT);
    let finish = |answer: String| network.command("auth.login.finish", json!({ "url": answer }));
    assert!(
        finish(format!("{APP_REDIRECT}?state=other&code=c"))
            .await
            .is_err()
    );
    network
        .command("auth.login.cancel", json!({}))
        .await
        .unwrap();
    let right = format!("{APP_REDIRECT}?state={}&code=c", value("state"));
    assert!(finish(right).await.is_err());
    assert_eq!(server.asked().len(), 1);
}

#[tokio::test]
async fn a_sign_in_that_the_owner_did_not_allow_ends_without_an_error_to_show() {
    let server = Script::start().await;
    server.answers([(200, json!({"id":"intruder","handle":"intruder"}))]);
    let (_root, network) = client(&server.address);
    let mut sign_ins = network.hear_sign_ins();
    let mut events = network.events();
    let tokens = Tokens {
        access_token: "token".to_owned().into(),
        refresh_token: None,
        expires_at: 0,
    };
    let login = tokio::spawn({
        let network = network.clone();
        async move {
            network
                .complete_login(
                    network.account(),
                    std::future::ready(Ok(tokens)),
                    CancellationToken::new(),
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
    let mut answer = events.recv().await.unwrap().event.told();
    crate::text::render(&mut answer, crate::text::Language::English);
    assert_eq!(
        answer,
        json!({"type":"command.error","requestId":REQUEST,"operation":"auth.login.start",
            "message":"You did not allow this in Kodosi.","cause":"declined"})
    );
    assert!(
        network.identity().is_none(),
        "the account must remain signed out"
    );
    assert_eq!(server.asked().len(), 1);
}

#[tokio::test]
async fn a_friend_list_that_cannot_be_read_lets_no_friend_request_out() {
    let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = Arc::clone(&sent);
    let address = serve(move |request| {
        if let Some(answer) = admits(&request.line) {
            return answer;
        }
        match request.line.as_str() {
            "GET /api/me/friend-list" => (503, Value::Null),
            "GET /api/friends" => (200, json!([])),
            "GET /api/friends/requests" => (200, json!({"incoming":[],"outgoing":[]})),
            line => {
                kept.lock().unwrap().push(line.to_owned());
                (204, Value::Null)
            }
        }
    })
    .await;
    let (_root, network, _user) = signed_in_at(&address).await;
    let carl = Uuid::now_v7().to_string();
    for username in [
        "carl".to_owned(),
        format!("kodosi:carl:{}", "ab".repeat(32)),
    ] {
        let befriend = Command::Befriend {
            username,
            request_id: REQUEST.to_owned(),
        };
        assert!(network.execute(&befriend, Some(&carl)).await.is_err());
    }
    assert_eq!(*sent.lock().unwrap(), Vec::<String>::new());
}

#[tokio::test]
async fn a_device_uploads_its_kept_friend_list_only_to_a_server_without_one() {
    for (stored, uploads) in [
        ((404, json!({"error": "No friend list."})), true),
        ((200, json!({"revision": 1, "lists": []})), false),
    ] {
        let server = Script::start().await;
        let (_root, network, credentials, _, _) = friends_kept_at(&server.address).await;
        server.answers([stored]);
        if uploads {
            server.answers([(204, Value::Null)]);
        }
        let synced = network.sync_friends(&credentials).await;
        let requests = server.asked();
        let last = requests.last().unwrap();
        if uploads {
            assert_eq!(synced.unwrap().1.revision, 3);
            assert!(last.starts_with("PUT /api/me/friend-list "));
        } else {
            assert!(
                matches!(synced, Err(Error::Trust(_))),
                "the server is behind this device"
            );
            assert!(last.starts_with("GET /api/me/friend-list?after=1"));
        }
    }
}

#[tokio::test]
async fn a_replaced_account_gets_its_own_keys_and_never_inherits_approval() {
    for missing in [true, false] {
        let server = Script::start().await;
        let (_root, network, old, _) = approved_at(&server.address).await;
        old.account.state().settled = true;
        let (_, new) = crate::projects::crypto::tests::person();
        let saved =
            r#"{"access_token":"saved","refresh_token":null,"expires_at":18446744073709551615}"#;
        network.inner.secrets.store("tokens", saved).unwrap();
        let devices = (200, serde_json::to_value(&new).unwrap());
        let absent = (404, json!({}));
        let profile = (200, json!({"id": new.user_id}));
        if missing {
            old.account.pass.still_untold();
            server.answers([(403, json!({})), absent.clone()]);
        } else {
            server.answers([devices.clone()]);
        }
        server.answers([profile.clone(), profile, devices, absent]);
        network.look_after_sign_in().await.unwrap();
        assert!(old.account.lifetime.is_cancelled());
        network.look_after_sign_in().await.unwrap();

        let current = network.identity().unwrap();
        assert_eq!(current.user_id, new.user_id);
        assert_ne!(current.device_id, old.keys.device_id);
        assert!(!current.enrolled);
        assert!(network.pins().unwrap().contains(&old.user_id));
        assert!(network.ended().is_none());
    }
}
