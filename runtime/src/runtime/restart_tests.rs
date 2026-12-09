use super::super::tests::listed_session as kept;
use super::*;

#[test]
fn a_restart_is_quiet_only_while_no_task_runs_and_nobody_else_is_in() {
    let me = Some("ana");
    let resting = [
        kept(json!({"prompt": true, "connectedUsers": ["ana"]})),
        kept(json!({"program": "claude", "programStatus": {"state": "idle"}})),
    ];
    assert_eq!(cost(&resting, me), (0, false));
    for used in [
        json!({"program": "claude", "programStatus": {"state": "working"}}),
        json!({"program": "claude", "programStatus": {"state": "blocked", "kind": "permission"}}),
        json!({"program": "claude", "programStatus": {"state": "idle"}, "helpers": 1}),
        json!({"prompt": true, "connectedUsers": ["ana", "ben"]}),
    ] {
        assert_eq!(cost([&kept(used)], me), (0, true));
    }
    assert_eq!(cost([&kept(json!({"program": "sleep"}))], me), (1, false));
}
