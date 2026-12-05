use super::*;
use crate::{
    identity::{
        friends::{FriendList, Head},
        keys::DeviceKeys,
    },
    network::{
        BackendConfig,
        backend_client::tests::{compatible_server, scripted_backend, signed_in_at},
        wire::Change,
    },
};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;
use zeroize::Zeroizing;

#[tokio::test]
async fn project_notifications_use_the_renewed_token_on_the_existing_connection() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let project = Uuid::now_v7();
    let server = tokio::spawn(async move {
        let replies = [
            (200, crate::network::http::current_versions()),
            (
                200,
                json!({"challengeId": Uuid::now_v7(), "challengeBytes": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}),
            ),
            (200, json!({"session": "fixture-session"})),
            (
                200,
                json!({"projects": [{"id": project}], "invitations": []}),
            ),
            (200, json!({})),
            (
                403,
                json!({"error": "fixture project is no longer available"}),
            ),
        ];
        let mut asked = None;
        for reply in replies {
            asked = Some(crate::network::fake_backend::answer_next(&listener, |_| reply).await);
        }
        asked.unwrap().head
    });
    let storage = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("http://{address}/").parse().unwrap(),
        issuer: format!("http://{address}"),
        client_id: "test".into(),
        scopes: vec![],
        data_root: storage.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    let user = Uuid::now_v7().to_string();
    let admitted = {
        let state = network.inner.state.lock().await;
        Credentials {
            user_id: user.clone(),
            display_name: "You".to_owned(),
            handle: String::new(),
            token: Zeroizing::new("expired-token".into()),
            keys: Arc::new(DeviceKeys::load_or_create(&state.secrets, &user).unwrap()),
            enrolled: true,
            notice: None,
            generation: network.generation(),
            cancel: state.account_cancel.clone(),
        }
    };
    let mut renewed = admitted.clone();
    renewed.token = Zeroizing::new("renewed-token".into());
    *network.inner.credentials.write().unwrap() = Some(renewed);
    let mut waiting = Waiting::default();
    waiting.add(&Change::of("projects")).unwrap();
    tokio::time::timeout(
        Duration::from_secs(5),
        network.refresh_waiting(&admitted, &mut waiting),
    )
    .await
    .unwrap()
    .unwrap();
    let request = server.await.unwrap().to_ascii_lowercase();
    assert!(request.starts_with(&format!("get /api/projects/{project}/keys?")));
    assert!(request.contains("authorization: bearer renewed-token\r\n"));
    assert!(!request.contains("expired-token"));
}

#[tokio::test]
async fn a_friend_list_that_fails_its_check_waits_and_the_other_changes_still_arrive() {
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
    let server = scripted_backend(
        listener,
        vec![
            compatible_server(),
            (
                200,
                json!({"challengeId": Uuid::now_v7(), "challengeBytes": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}),
            ),
            (200, json!({"session": "fixture-session"})),
            (200, json!([])),
            (200, json!([])),
            (200, json!({"incoming": [], "outgoing": []})),
            (200, json!([])),
            (200, json!({"revision": 1, "lists": []})),
        ],
    );
    let mut events = network.events();
    let mut waiting = Waiting::default();
    for surface in ["friends", "sessions"] {
        waiting.add(&Change::of(surface)).unwrap();
    }
    tokio::time::timeout(
        Duration::from_secs(5),
        network.refresh_waiting(&credentials, &mut waiting),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(waiting.is_empty());
    let requests = server.await.unwrap();
    assert_eq!(requests[3], "GET /api/sessions");
    assert!(
        requests
            .last()
            .unwrap()
            .starts_with("GET /api/me/friend-list")
    );
    let told = std::iter::from_fn(|| events.try_recv().ok())
        .map(|sent| sent.event)
        .collect::<Vec<_>>();
    assert_eq!(
        told.iter()
            .map(|event| event["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["network.sessions"]
    );
}
