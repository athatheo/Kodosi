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

#[test]
fn a_restored_agent_only_continues_automatically_when_ready_in_time() {
    for state in [ProgramState::Idle, ProgramState::Done] {
        assert_eq!(next(Some(state), true, false), Next::GoOn);
        assert_eq!(next(Some(state), true, true), Next::Offer);
        assert_eq!(next(Some(state), false, false), Next::Wait);
    }
    for late in [false, true] {
        for state in [
            None,
            Some(ProgramState::Working),
            Some(ProgramState::Blocked),
            Some(ProgramState::Error),
        ] {
            assert_ne!(next(state, false, late), Next::GoOn);
        }
    }
}
