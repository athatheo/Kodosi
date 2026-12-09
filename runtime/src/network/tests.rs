#[cfg(feature = "host")]
use super::*;

#[cfg(feature = "host")]
#[test]
fn the_server_hears_the_agent_and_its_state_but_not_its_text() {
    use crate::terminal::{
        BlockedKind, ContextPlace, PlaceKind, ProgramState, ProgramStatus, TerminalContext,
        TerminalMetadata,
    };
    let status = TerminalStatus::of(&TerminalMetadata {
        connected_users: vec![],
        directory: Some("/Users/someone/private".into()),
        repository_dir: Some("/Users/someone/secret-repo".into()),
        title: Some("A private title".into()),
        program: Some("claude".into()),
        account: Some(2),
        settings: None,
        pending: None,
        status: Some(ProgramStatus {
            state: ProgramState::Blocked,
            kind: Some(BlockedKind::Permission),
            progress: None,
            title: Some("Bash".into()),
            message: Some("rm -rf build".into()),
        }),
        context: Some(TerminalContext {
            place: Some(ContextPlace {
                kind: PlaceKind::Remote,
                name: "private-server".into(),
            }),
            root: true,
        }),
        canvas: None,
        screen_available: true,
        face: None,
        helpers: 0,
        look: crate::terminal::TerminalLook::Light,
        stopped: true,
        changes: Some(crate::worktree::WorktreeChanges {
            added: 120,
            removed: 34,
        }),
    });
    let bytes = serde_json::to_vec(&status).unwrap();
    assert_eq!(
        bytes,
        br#"{"program":"claude","account":2,"state":"blocked","kind":"permission"}"#
    );
    let notice = |status: Value| {
        wire::TerminalNotice::read(&serde_json::json!({"sessionId": Uuid::nil(),
            "incarnationId": Uuid::nil(), "online": true, "status": status}))
    };
    assert_eq!(
        notice(serde_json::from_slice(&bytes).unwrap())
            .unwrap()
            .status,
        Some(status)
    );
    for ignored in [
        serde_json::json!({"program":"other"}),
        serde_json::json!({"state":"working","kind":"permission"}),
        serde_json::json!({"account":1,"state":"working"}),
    ] {
        assert_eq!(notice(ignored).unwrap().status, None);
    }
    assert!(notice(serde_json::json!({"state":"blocked","message":"Allow?"})).is_err());
}
