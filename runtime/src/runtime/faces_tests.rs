use serde_json::json;

use super::*;
use crate::runtime::tests::{ANA, session};
use crate::terminal::TerminalFace::{Chat, Terminal};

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
