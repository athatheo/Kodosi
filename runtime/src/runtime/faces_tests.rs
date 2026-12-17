use serde_json::json;

use super::*;
use crate::runtime::tests::{ANA, session};
use crate::terminal::TerminalFace::{Chat, Terminal};

#[tokio::test]
async fn chat_launch_and_close_cover_the_shell_without_claiming_a_live_chat() {
    let root = tempfile::tempdir().unwrap();
    let mut faces = faces(&root);
    let mut entry = session("a", json!({}));
    faces.start_chat(&entry.id);
    faces.follow(ANA, std::slice::from_ref(&entry));
    faces.present(ANA, &mut entry);
    assert_eq!(entry.shown_face, Chat);
    assert!(entry.starting_chat && entry.face.is_none());

    entry.face = Some(Chat);
    faces.follow(ANA, std::slice::from_ref(&entry));
    faces.present(ANA, &mut entry);
    assert!(!entry.starting_chat);
    faces.close_chat(&entry.id);
    entry.face = None;
    faces.follow(ANA, std::slice::from_ref(&entry));
    faces.present(ANA, &mut entry);
    assert_eq!(entry.shown_face, Chat);
    assert_eq!(entry.status, SessionStatus::Closing);
    assert!(entry.face.is_none());
}

#[tokio::test]
async fn a_chat_launch_yields_to_authentication_timeout_or_an_explicit_terminal_pick() {
    let root = tempfile::tempdir().unwrap();
    let mut faces = faces(&root);
    let mut entry = session(
        "a",
        json!({"programStatus":{"state":"blocked","kind":"auth"}}),
    );
    faces.start_chat(&entry.id);
    faces.follow(ANA, std::slice::from_ref(&entry));
    faces.present(ANA, &mut entry);
    assert_eq!(entry.shown_face, Terminal);
    entry.program_status = None;
    faces.start_chat(&entry.id);
    assert!(faces.expire(faces.due().unwrap()));
    faces.present(ANA, &mut entry);
    assert_eq!(entry.shown_face, Terminal);
    faces.start_chat(&entry.id);
    faces.pick(ANA, &entry.id, Terminal, Some(&entry));
    entry.face = Some(Chat);
    faces.follow(ANA, std::slice::from_ref(&entry));
    faces.present(ANA, &mut entry);
    assert_eq!(entry.shown_face, Terminal);
}

fn faces(root: &tempfile::TempDir) -> Faces {
    Faces::load(root.path())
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
