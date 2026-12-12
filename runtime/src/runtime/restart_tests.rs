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

#[tokio::test(start_paused = true)]
async fn returning_even_between_ticks_revokes_the_cached_restart_and_needs_a_full_quiet_period() {
    use crate::{network::BackendEvent, protocol::Presence};
    use tokio_util::sync::CancellationToken;

    let (mut runtime, _root) = super::super::tests::registry_fixture();
    let client = Uuid::now_v7();
    let lifetime = CancellationToken::new();
    let quiet = |runtime: &Runtime| runtime.cached_events["system.restart"]["quiet"] == true;
    let elsewhere = |runtime: &mut Runtime, here| {
        runtime.network_event(BackendEvent {
            generation: runtime.network.generation(),
            user_id: None,
            event: json!({"type":"network.presence","heard":true,"kodosi":false,"here":here}),
        })
    };
    runtime.tell_restart();
    for remote in [false, true] {
        tokio::time::advance(QUIET_FOR).await;
        runtime.tell_restart();
        assert!(quiet(&runtime));
        for here in [true, false] {
            if remote {
                elsewhere(&mut runtime, here);
            } else {
                let presence = if here {
                    Presence::Kodosi
                } else {
                    Presence::Idle
                };
                runtime
                    .attention
                    .present(client, presence, lifetime.clone());
                runtime.attend();
            }
            assert!(!quiet(&runtime));
        }
        runtime.tell_restart();
        assert!(!quiet(&runtime));
        tokio::time::advance(QUIET_FOR - Duration::from_millis(1)).await;
        runtime.tell_restart();
        assert!(!quiet(&runtime));
    }
}

#[tokio::test(start_paused = true)]
async fn switching_accounts_does_not_inherit_a_quiet_period() {
    let (mut runtime, _root) = super::super::tests::registry_fixture();
    runtime.tell_restart();
    tokio::time::advance(QUIET_FOR).await;
    runtime.restart.retell();
    runtime.tell_restart();
    assert_eq!(runtime.cached_events["system.restart"]["quiet"], false);
}
