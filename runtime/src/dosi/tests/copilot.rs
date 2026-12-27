//! An agent that is a server for many turns.

use super::rig::*;

fn prompts(rig: &Rig) -> Vec<String> {
    let log = rig.file("copilot_log");
    let requests = log.lines().map(serde_json::from_str::<serde_json::Value>);
    let prompts = requests.map(|line| line.unwrap()["params"]["prompt"].clone());
    prompts
        .filter_map(|prompt| prompt.as_str().map(str::to_owned))
        .collect()
}

fn lose_conversation(rig: &mut Rig) {
    std::fs::write(rig.base.join("missing"), "").unwrap();
    rig.reopen();
}

#[tokio::test]
async fn copilot_runs_many_turns_and_starts_over_when_it_lost_its_session() {
    let mut rig = Rig::with(Agent::Copilot);
    for turn in ["first turn", "second turn"] {
        rig.send(turn);
        rig.idle().await;
    }
    assert_eq!(prompts(&rig), ["first turn", "second turn"]);
    assert_eq!(replies(&rig.items())[1], "Copilot: second turn");

    lose_conversation(&mut rig);
    rig.send("after missing");
    rig.idle().await;
    let log = rig.file("copilot_log");
    let opened = ["session.resume", "session.create"].map(|method| log.matches(method).count());
    assert_eq!(opened, [1, 2]);
    let all = prompts(&rig);
    let [_, _, last] = all.as_slice() else {
        panic!("one prompt for each turn: {log}");
    };
    assert!(last.contains("The person: first turn"));
    assert!(last.contains("You: Copilot: second turn") && last.ends_with("after missing"));
}

#[tokio::test]
async fn a_spoken_prompt_joining_warm_up_reaches_the_resumed_session_once() {
    let mut rig = Rig::with(Agent::Copilot);
    rig.send("first");
    rig.idle().await;
    rig.reopen();
    let conversation = rig.engine.chat.conversation_id().unwrap().to_owned();
    rig.engine.warm(&conversation);
    // Let the runner start the process, but leave the resume response unread.
    let started = rig.engine.next().await;
    started(&mut rig.engine);
    rig.engine
        .send("next", vec![], None, None, Some(DosiVoice::Local))
        .unwrap();
    rig.idle().await;
    let sent = prompts(&rig);
    assert_eq!(sent.len(), 2);
    assert!(sent[1].ends_with("next"));
    assert_eq!(rig.file("copilot_log").matches("session.resume").count(), 1);
}

#[tokio::test]
async fn a_failed_or_stopped_turn_ends_once_and_the_next_message_runs() {
    let mut rig = Rig::with(Agent::Copilot);
    // An agent that says "idle" after an error does not end the next turn with it.
    rig.send("fail then idle");
    rig.send("second");
    rig.idle().await;
    assert_eq!(prompts(&rig), ["fail then idle", "second"]);
    assert_eq!(replies(&rig.items()), ["Copilot: second"]);

    // A prompt that the agent may have read is not sent again.
    rig.send("ambiguous");
    rig.idle().await;
    assert_eq!(notices(&rig.items(), DosiTone::Failed), 2);
    rig.send("fourth");
    rig.idle().await;
    assert_eq!(prompts(&rig)[2..], ["ambiguous", "fourth"]);

    // A stop while the agent looks for its conversation.
    lose_conversation(&mut rig);
    rig.send("interrupted");
    rig.send("last");
    rig.until(|rig| rig.engine.desktop_process().is_some())
        .await;
    rig.stop();
    rig.idle().await;
    let all = prompts(&rig);
    assert_eq!(all.len(), 5);
    assert!(all[4].ends_with("last"));
}

#[tokio::test]
async fn an_agent_that_never_gets_ready_does_not_get_the_message_later() {
    let mut rig = Rig::with(Agent::Copilot);
    rig.send("expired");
    rig.send("queued");
    rig.until(|rig| rig.engine.desktop_process().is_some())
        .await;
    rig.engine.tick(Instant::now() + Duration::from_hours(1));
    rig.idle().await;
    assert_eq!(prompts(&rig), ["queued"]);
}
