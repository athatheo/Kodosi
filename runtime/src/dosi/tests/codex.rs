//! Dosi must neither repeat a submitted command nor show a helper's or a different turn's words.

use super::*;

fn request(line: &str) -> Value {
    serde_json::from_str(line).unwrap()
}

fn opening(thread: Option<&str>) -> Box<dyn Adapter> {
    let mut agent = adapter(Agent::Codex).unwrap();
    let launch = agent.launch(&Choice {
        conversation: thread,
        resume: thread.is_some(),
        model: Some("gpt-6.3-astra"),
        effort: Some("high"),
        system_prompt: "Speak plainly.",
        directory: std::path::Path::new("/tmp/dosi"),
    });
    let hello = request(launch.first.as_deref().unwrap());
    assert_eq!(hello["method"], "initialize");
    let opened = agent.parse(&json!({"id":hello["id"],"result":{}}));
    let [Event::Reply(ready), Event::Reply(start)] = opened.as_slice() else {
        panic!("Codex did not open a thread: {opened:?}");
    };
    assert_eq!(request(ready)["method"], "initialized");
    let start = request(start);
    let params = &start["params"];
    assert_eq!(params["developerInstructions"], "Speak plainly.");
    assert_eq!(params["model"], "gpt-6.3-astra");
    assert_eq!(params["threadId"], json!(thread));
    if thread.is_some() {
        assert_eq!(start["method"], "thread/resume");
        assert_eq!(params["excludeTurns"], true);
    } else {
        assert_eq!(start["method"], "thread/start");
    }
    assert!(agent.sets_up());
    assert!(agent.message("too early").is_none());
    agent
}

fn opened(thread: Option<&str>) -> Box<dyn Adapter> {
    let mut agent = opening(thread);
    let events = agent.parse(&json!({"id":1,"result":{"thread":{"id":"root"}}}));
    assert_eq!(events, [Event::Conversation("root".to_owned())]);
    assert!(!agent.sets_up());
    agent
}

fn begin(agent: &mut Box<dyn Adapter>, turn: &str) {
    let sent = request(&agent.message("Continue").unwrap());
    assert_eq!(sent["method"], "turn/start");
    assert_eq!(sent["params"]["threadId"], "root");
    assert_eq!(sent["params"]["input"][0]["text"], "Continue");
    assert_eq!(sent["params"]["model"], "gpt-6.3-astra");
    assert_eq!(sent["params"]["effort"], "high");
    assert!(
        agent
            .parse(&json!({"id":sent["id"],"result":{"turn":{"id":turn}}}))
            .is_empty()
    );
}

fn update(method: &str, mut params: Value) -> Value {
    params["threadId"] = json!("root");
    params["turnId"] = json!("a");
    json!({"method":method,"params":params})
}

#[test]
fn streamed_answers_and_tools_belong_to_one_turn() {
    let mut codex = opened(None);
    begin(&mut codex, "a");
    let piece = update(
        "item/agentMessage/delta",
        json!({"itemId":"i2","delta":"api "}),
    );
    let mut helper = piece.clone();
    helper["params"]["threadId"] = json!("helper");
    let mut command = json!({"id":"i1","type":"commandExecution","command":"/bin/zsh -lc 'kodosi session read api'"});
    let start = update("item/started", json!({"item":command}));
    command["exitCode"] = json!(1);
    command["aggregatedOutput"] = json!("$ ");
    let events = said(
        &mut codex,
        [
            helper,
            start,
            update("item/completed", json!({"item":command})),
            piece.clone(),
            update(
                "item/reasoning/textDelta",
                json!({"itemId":"why","delta":"private"}),
            ),
            update(
                "item/completed",
                json!({"item":{"id":"i2","type":"agentMessage","text":"api waits."}}),
            ),
            update(
                "turn/completed",
                json!({"turn":{"id":"a","status":"completed"}}),
            ),
        ],
    );
    assert_eq!(
        events,
        [
            tool_start("i1", "shell", json!({"command":"kodosi session read api"})),
            tool_end("i1", true, "$ "),
            words("i2", "api ", false, false),
            words("i2", "api waits.", false, true),
            end(None),
        ]
    );
    begin(&mut codex, "b");
    assert!(codex.parse(&piece).is_empty());
    let stop = request(&codex.interrupt().unwrap());
    assert_eq!(stop["method"], "turn/interrupt");
    assert_eq!(stop["params"], json!({"threadId":"root","turnId":"b"}));
    assert!(
        codex
            .parse(&update(
                "turn/completed",
                json!({"turn":{"id":"a","status":"completed"}})
            ))
            .is_empty()
    );
    let ended = codex.parse(&update(
        "turn/completed",
        json!({"turn":{"id":"b","status":"interrupted"}}),
    ));
    assert_eq!(ended, [end(None)]);
}

#[test]
fn only_a_missing_thread_before_submission_can_be_restarted() {
    let missing = json!({"error":{"message":"no rollout found for thread id root"},"id":1});
    let mut resume = opening(Some("root"));
    assert_eq!(resume.parse(&missing), [Event::ConversationLost]);
    let mut changed = opening(Some("root"));
    assert_eq!(
        changed.parse(&json!({"id":1,"result":{"thread":{"id":"other"}}})),
        [Event::TurnEnd {
            failed: true,
            problem: None
        }]
    );
    let mut resumed = opened(Some("root"));
    let send = request(&resumed.message("Run exactly once").unwrap());
    let error = json!({"id":send["id"],"error":missing["error"]});
    assert_eq!(
        resumed.parse(&error),
        [end(Some("no rollout found for thread id root"))]
    );
}

#[test]
fn codex_can_withdraw_text_before_finishing() {
    let mut codex = opened(Some("root"));
    begin(&mut codex, "a");
    let events = said(
        &mut codex,
        [
            update(
                "item/agentMessage/delta",
                json!({"itemId":"i","delta":"draft"}),
            ),
            update(
                "item/completed",
                json!({"item":{"id":"i","type":"agentMessage","text":"draft","moderation":{"moderated":true}}}),
            ),
            update(
                "turn/completed",
                json!({"turn":{"id":"a","status":"failed","error":{"message":"stream closed"}}}),
            ),
        ],
    );
    assert_eq!(
        events,
        [
            words("i", "draft", false, false),
            Event::Retract { block: "i".into() },
            end(Some("stream closed"))
        ]
    );
}
