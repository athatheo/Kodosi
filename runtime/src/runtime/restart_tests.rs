use super::super::tests::listed_session as kept;
use super::*;

#[test]
fn restart_cost_counts_each_stopped_process_and_any_busy_or_shared_session() {
    let mine = kept(json!({"prompt": true, "connectedUsers": ["ana"]}));
    let idle = kept(json!({"program": "claude", "programStatus": {"state": "idle"}}));
    let process = kept(json!({"program": "sleep"}));
    let blockers = [
        json!({"program": "claude", "programStatus": {"state": "working"}}),
        json!({"program": "claude", "programStatus": {"state": "blocked", "kind": "permission"}}),
        json!({"program": "claude", "programStatus": {"state": "idle"}, "helpers": 1}),
        json!({"prompt": true, "connectedUsers": ["ana", "ben"]}),
    ]
    .map(kept);
    for count in 0..=4 {
        for mask in 0..1 << blockers.len() {
            let mut entries = vec![&process; count];
            entries.extend([&mine, &idle]);
            for (index, blocker) in blockers.iter().enumerate() {
                if mask & (1 << index) != 0 {
                    entries.push(blocker);
                }
            }
            let expected = (count as u32, mask != 0);
            assert_eq!(cost(entries.iter().copied(), Some("ana")), expected);
            assert_eq!(cost(entries.iter().copied().rev(), Some("ana")), expected);
            assert_eq!(cost(entries, None), (count as u32, true));
        }
    }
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
