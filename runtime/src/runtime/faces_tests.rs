use serde_json::json;

use super::*;
use crate::runtime::tests::{ANA, session};
use crate::terminal::TerminalFace::{Chat, Terminal};

fn faces(root: &tempfile::TempDir) -> Faces {
    Faces::load(root.path())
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
