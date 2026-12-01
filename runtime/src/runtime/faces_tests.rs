use serde_json::json;

use super::*;
use crate::terminal::TerminalFace::{Chat, Terminal};

const ANA: Option<&str> = Some("ana");

fn session(id: &str, fields: serde_json::Value) -> SessionEntry {
    let mut entry = json!({
        "id": id, "kind": "remote", "connectionState": "connected", "ownerUserId": "ana",
        "hostDeviceId": "studio",
    });
    if let (Some(entry), serde_json::Value::Object(fields)) = (entry.as_object_mut(), fields) {
        entry.extend(fields);
    }
    super::super::tests::listed_session(entry)
}

fn faces(root: &tempfile::TempDir) -> Faces {
    Faces::load(root.path())
}

#[tokio::test]
async fn a_pick_holds_until_the_agent_reports_another_face_than_at_the_pick() {
    let root = tempfile::tempdir().unwrap();
    let mut faces = faces(&root);
    let in_chat = session("a", json!({"face": "chat"}));
    faces.pick(ANA, "a", Terminal, Some(&in_chat));
    faces.follow(ANA, std::slice::from_ref(&in_chat));
    assert_eq!(faces.shown(ANA, &in_chat), Terminal);
    let quiet = session("a", json!({}));
    faces.follow(ANA, std::slice::from_ref(&quiet));
    assert_eq!(faces.shown(ANA, &quiet), Terminal);
    let at_sign_in = session("a", json!({"face": "terminal"}));
    faces.follow(ANA, std::slice::from_ref(&at_sign_in));
    faces.follow(ANA, std::slice::from_ref(&in_chat));
    assert_eq!(faces.shown(ANA, &in_chat), Chat);
}

#[tokio::test]
async fn a_pick_before_the_agent_reports_a_face_ends_at_its_first_face() {
    let root = tempfile::tempdir().unwrap();
    let mut faces = faces(&root);
    faces.pick(ANA, "a", Chat, None);
    let started = session("a", json!({}));
    faces.follow(ANA, std::slice::from_ref(&started));
    assert_eq!(faces.shown(ANA, &started), Chat);
    let at_sign_in = session("a", json!({"face": "terminal"}));
    faces.follow(ANA, std::slice::from_ref(&at_sign_in));
    assert_eq!(faces.shown(ANA, &at_sign_in), Terminal);
}

#[tokio::test]
async fn a_pick_follows_its_session_to_the_restart_on_the_same_computer_of_the_same_owner() {
    let root = tempfile::tempdir().unwrap();
    let mut faces = faces(&root);
    let old = session("old", json!({}));
    faces.pick(ANA, "old", Chat, Some(&old));
    let restart = session("new", json!({"restoredFrom": "old"}));
    for other in [
        session("new", json!({"restoredFrom": "old", "ownerUserId": "ben"})),
        session(
            "new",
            json!({"restoredFrom": "old", "hostDeviceId": "laptop"}),
        ),
    ] {
        faces.follow(ANA, std::slice::from_ref(&other));
        assert_eq!(faces.shown(ANA, &other), Terminal);
    }
    faces.follow(ANA, &[old.clone(), restart.clone()]);
    assert_eq!(faces.shown(ANA, &old), Chat);
    assert_eq!(faces.shown(ANA, &restart), Terminal);
    faces.follow(ANA, std::slice::from_ref(&restart));
    assert_eq!(faces.shown(ANA, &restart), Chat);
}

#[tokio::test]
async fn a_pick_follows_a_session_that_this_device_restored_before_the_service_names_its_computer()
{
    let root = tempfile::tempdir().unwrap();
    let mut faces = faces(&root);
    faces.pick(
        ANA,
        "old",
        Chat,
        Some(&session("old", json!({"kind": "local"}))),
    );
    let restored = session(
        "new",
        json!({"kind": "local", "restoredFrom": "old", "hostDeviceId": null}),
    );
    faces.follow(ANA, std::slice::from_ref(&restored));
    assert_eq!(faces.shown(ANA, &restored), Chat);
}

#[tokio::test]
async fn a_pick_that_moves_to_a_session_with_a_newer_pick_gives_way_to_it() {
    let root = tempfile::tempdir().unwrap();
    let mut faces = faces(&root);
    let old = session("old", json!({"face": "terminal"}));
    let restart = session("new", json!({"restoredFrom": "old"}));
    faces.pick(ANA, "old", Chat, Some(&old));
    faces.pick(ANA, "new", Terminal, Some(&restart));
    faces.follow(ANA, &[old, restart.clone()]);
    faces.follow(ANA, std::slice::from_ref(&restart));
    assert_eq!(faces.shown(ANA, &restart), Terminal);
    let at_sign_in = session("new", json!({"face": "terminal", "restoredFrom": "old"}));
    faces.follow(ANA, std::slice::from_ref(&at_sign_in));
    assert_eq!(faces.shown(ANA, &at_sign_in), Terminal);
}

#[tokio::test]
async fn the_pick_of_a_session_that_is_away_stays_and_the_oldest_picks_go_first() {
    let root = tempfile::tempdir().unwrap();
    let mut faces = faces(&root);
    faces.pick(ANA, "away", Chat, None);
    faces.follow(ANA, &[session("here", json!({}))]);
    assert_eq!(faces.shown(ANA, &session("away", json!({}))), Chat);
    for number in 0..MOST_PICKS {
        faces.pick(ANA, &format!("later-{number}"), Chat, None);
    }
    assert_eq!(faces.shown(ANA, &session("away", json!({}))), Terminal);
    assert_eq!(faces.shown(ANA, &session("later-0", json!({}))), Chat);
}

#[tokio::test]
async fn picks_come_back_from_the_disk_for_their_account_only() {
    let root = tempfile::tempdir().unwrap();
    let mut first = faces(&root);
    first.pick(ANA, "a", Chat, None);
    first.pick(None, "local", Chat, None);
    first.saved().await;
    let again = faces(&root);
    let a = session("a", json!({}));
    assert_eq!(again.shown(ANA, &a), Chat);
    assert_eq!(again.shown(Some("ben"), &a), Terminal);
    assert_eq!(again.shown(None, &a), Terminal);
    assert_eq!(again.shown(None, &session("local", json!({}))), Chat);
}
