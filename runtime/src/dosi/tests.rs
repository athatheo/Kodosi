use serde_json::{Value, json};

use uuid::{NoContext, Timestamp, Uuid};

use super::{
    engine::{
        adapters::{Adapter, Choice, Event, Launch, adapter},
        folder,
        process::Input,
    },
    store::Marks,
};
use crate::agents::Agent;

#[test]
fn preparing_a_workspace_preserves_user_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(dir.path())
        .unwrap()
        .join(".kodosi")
        .join("dosi");
    folder::prepare(&root, &super::PerFile::default()).unwrap();
    let edits = [
        (
            "AGENTS.md",
            "# My workspace\n\n# Kodosi CLI reference for Dosi\n",
        ),
        ("CLAUDE.md", "@AGENTS.md\nCustom Claude note.\n"),
        ("watching.md", "Follow the release.\n"),
    ];
    for (file, text) in edits {
        std::fs::write(root.join(file), text).unwrap();
    }
    folder::prepare(&root, &super::PerFile::default()).unwrap();
    for (file, text) in edits {
        assert_eq!(std::fs::read_to_string(root.join(file)).unwrap(), text);
    }
}

#[cfg(unix)]
mod copilot;
#[cfg(unix)]
mod files;
mod history;
#[cfg(unix)]
mod requests;
#[cfg(unix)]
mod rig;
#[cfg(unix)]
mod stubs;
#[cfg(unix)]
mod turns;

fn said(agent: &mut Box<dyn Adapter>, lines: impl IntoIterator<Item = Value>) -> Vec<Event> {
    let lines = lines.into_iter();
    lines.flat_map(|line| agent.parse(&line)).collect()
}

fn words(block: &str, text: &str, thought: bool, done: bool) -> Event {
    Event::Words {
        block: block.to_owned(),
        text: text.to_owned(),
        thought,
        done,
    }
}

fn tool_start(id: &str, name: &str, input: Value) -> Event {
    Event::ToolStart {
        id: id.to_owned(),
        name: name.to_owned(),
        input,
    }
}

fn tool_end(id: &str, failed: bool, output: &str) -> Event {
    Event::ToolEnd {
        id: id.to_owned(),
        failed,
        output: output.to_owned(),
    }
}

fn end(problem: Option<&str>) -> Event {
    Event::TurnEnd {
        failed: problem.is_some(),
        problem: problem.map(str::to_owned),
    }
}

#[test]
fn claude_api_failure_is_not_an_answer_and_survives_a_missing_result() {
    let problem = "Not logged in · Please run /login";
    let failure = json!({"type":"assistant","is_api_error_message":true,"error":"authentication_failed",
        "message":{"content":[{"type":"text","text":problem}]}});
    let mut claude = adapter(Agent::Claude).unwrap();
    assert_eq!(said(&mut claude, [failure.clone()]), []);
    assert_eq!(claude.problem().as_deref(), Some(problem));
    let result = json!({"type":"result","subtype":"success","is_error":true,"result":""});
    assert_eq!(said(&mut claude, [failure, result]), [end(Some(problem))]);
}

#[test]
fn claude_repeats_no_words_and_may_use_every_tool() {
    let piece = |event: Value| json!({"type":"stream_event","event":event});
    let whole =
        |id: &str, block: Value| json!({"type":"assistant","message":{"id":id,"content":[block]}});
    let mut claude = adapter(Agent::Claude).unwrap();
    let events = said(
        &mut claude,
        [
            json!({"type":"system","subtype":"init","session_id":"s1"}),
            piece(json!({"type":"message_start","message":{"id":"m1"}})),
            piece(
                json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}),
            ),
            piece(
                json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Look."}}),
            ),
            whole("m1", json!({"type":"thinking","thinking":"Look."})),
            piece(json!({"type":"content_block_start","index":1,"content_block":{"type":"text"}})),
            piece(
                json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Two "}}),
            ),
            whole("m1", json!({"type":"text","text":"Two wait."})),
            whole(
                "m2",
                json!({"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}),
            ),
            json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"api"}]}]}}),
            json!({"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}),
            json!({"type":"result","subtype":"success","is_error":false,"result":"Two wait."}),
        ],
    );
    let allowed = json!({"behavior":"allow","updatedInput":{"command":"ls"}});
    let allowed = json!({"subtype":"success","request_id":"r1","response":allowed});
    assert_eq!(
        events,
        [
            Event::Conversation("s1".to_owned()),
            words("m1:0", "Look.", true, false),
            words("m1:0", "Look.", true, true),
            words("m1:1", "Two ", false, false),
            words("m1:1", "Two wait.", false, true),
            tool_start("t1", "Bash", json!({"command":"ls"})),
            tool_end("t1", false, "api"),
            Event::Reply(json!({"type":"control_response","response":allowed}).to_string()),
            end(None),
        ]
    );
}

#[test]
fn codex_gets_the_selected_model_and_effort_even_when_resuming_a_thread() {
    let mut codex = adapter(Agent::Codex).unwrap();
    for resume in [false, true] {
        let choice = Choice {
            conversation: Some("th1"),
            resume,
            model: Some("gpt-6.3-astra"),
            effort: Some("high"),
            system_prompt: "",
            directory: std::path::Path::new("/tmp/dosi"),
        };
        let launch = codex.launch(&choice, Some("Continue"));
        let has = |pair: [&str; 2]| launch.arguments.windows(2).any(|args| args == pair);
        assert_eq!(has(["resume", "th1"]), resume);
        assert!(has(["-m", "gpt-6.3-astra"]));
        assert!(has(["--effort", "high"]));
        assert!(matches!(launch.input, Input::Whole(input) if input == "Continue"));
    }
}

#[test]
fn codex_tells_its_words_its_commands_and_why_a_turn_did_not_end() {
    let command = "/bin/zsh -lc 'kodosi session read api'";
    let mut codex = adapter(Agent::Codex).unwrap();
    let events = said(
        &mut codex,
        [
            json!({"type":"thread.started","thread_id":"th1"}),
            json!({"type":"item.started","item":{"id":"i1","type":"command_execution","command":command}}),
            json!({"type":"item.completed","item":{"id":"i1","type":"command_execution","command":command,"aggregated_output":"$ ","exit_code":1}}),
            json!({"type":"item.completed","item":{"id":"i2","type":"agent_message","text":"api waits."}}),
            json!({"type":"error","message":"stream disconnected"}),
        ],
    );
    assert_eq!(
        events,
        [
            Event::Conversation("th1".to_owned()),
            tool_start("i1", "shell", json!({"command":"kodosi session read api"})),
            tool_end("i1", true, "$ "),
            words("i2", "api waits.", false, true),
        ]
    );
    assert_eq!(codex.problem().as_deref(), Some("stream disconnected"));
}

#[test]
fn a_spoken_reply_loses_its_cues_and_no_other_word() {
    use super::{DosiBody, DosiVoice, conversation::Conversation, engine::Writing};

    let literal = "[warm](https://example.org) `[serious]` `` [warm] `` [1] [cur";
    for (voice, written, shown) in [
        (
            DosiVoice::Soniox,
            " [Excited] [warm] Ναι! [curious] 好。[SERIOUS]「好！」",
            "Ναι! 好。「好！」",
        ),
        (DosiVoice::Soniox, literal, literal),
        (DosiVoice::Local, "[excited] literal", "[excited] literal"),
    ] {
        let mut chat = Conversation::begun("chat".into());
        let mut writing = Writing::new("spoken".into(), Some(voice));
        for letter in written.chars() {
            writing.words(&mut chat, "one", &letter.to_string(), false, false);
        }
        let settled = writing.settle(&mut chat, false);
        assert!(matches!(&settled[0].body, DosiBody::Text { text, .. } if text == shown));
    }
}

#[test]
fn copilot_gets_the_message_once_its_session_is_open_and_tells_no_words_of_helpers_or_drafts() {
    let choice = |resume| Choice {
        conversation: Some("c1"),
        resume,
        model: None,
        effort: Some("low"),
        system_prompt: "You are Dosi.",
        directory: std::path::Path::new("/tmp/dosi"),
    };
    let request = |line: &str| serde_json::from_str::<Value>(line).unwrap();
    let asked = |launch: &Launch| match &launch.input {
        Input::Lines(Some(line)) => request(line),
        other => panic!("Copilot gets no request: {other:?}"),
    };
    let error =
        |asked: &Value, problem: &str| json!({"id":asked["id"],"error":{"message":problem}});
    let start = |resume| {
        let mut copilot = adapter(Agent::Copilot).unwrap();
        let asked = asked(&copilot.launch(&choice(resume), Some("Check api")));
        (copilot, asked)
    };

    let (mut resumed, resume) = start(true);
    assert_eq!(resume["method"], "session.resume");
    let lost = error(&resume, "Session not found: c1");
    assert_eq!(said(&mut resumed, [lost]), [Event::ConversationLost]);

    let (mut copilot, create) = start(false);
    assert_eq!(create["method"], "session.create");
    let without_effort = error(
        &create,
        "Model does not support reasoning effort configuration",
    );
    let retry = said(&mut copilot, [without_effort]);
    let [Event::Reply(retry)] = retry.as_slice() else {
        panic!("Copilot is not asked again: {retry:?}");
    };
    let retry = request(retry);
    assert!(!retry.to_string().contains("reasoningEffort"));
    let opened = said(
        &mut copilot,
        [json!({"id":retry["id"],"result":{"sessionId":"c1"}})],
    );
    let [Event::Conversation(_), Event::Reply(send)] = opened.as_slice() else {
        panic!("Copilot does not get the message: {opened:?}");
    };
    assert_eq!(
        request(send)["params"],
        json!({"sessionId":"c1","prompt":"Check api"})
    );

    let event =
        |event: Value| json!({"method":"session.event","params":{"sessionId":"c1","event":event}});
    let draft = json!({"fusionId":"f","phaseId":"p"});
    let events = said(
        &mut copilot,
        [
            event(
                json!({"type":"assistant.message","agentId":"helper","data":{"messageId":"x","content":"helper"}}),
            ),
            event(json!({"type":"session.idle","agentId":"helper","data":{}})),
            event(
                json!({"type":"assistant.message_delta","data":{"messageId":"x","deltaContent":"draft","fusion":draft}}),
            ),
            event(
                json!({"type":"assistant.reasoning","data":{"reasoningId":"x","content":"draft","fusion":draft}}),
            ),
            event(
                json!({"type":"assistant.reasoning_delta","data":{"reasoningId":"m1","deltaContent":"Checking"}}),
            ),
            event(
                json!({"type":"assistant.reasoning","data":{"reasoningId":"m1","content":"Checking api"}}),
            ),
            event(
                json!({"type":"tool.execution_start","data":{"toolCallId":"t1","toolName":"bash","arguments":{"command":"ls"}}}),
            ),
            event(
                json!({"type":"tool.execution_complete","data":{"toolCallId":"t1","success":true,"result":{"content":"api"}}}),
            ),
            event(
                json!({"type":"assistant.message_delta","data":{"messageId":"m1","deltaContent":"All ","fusion":{"commitId":"chosen"}}}),
            ),
            event(
                json!({"type":"assistant.message","data":{"messageId":"m1","content":"All good."}}),
            ),
            event(json!({"type":"session.idle","data":{}})),
        ],
    );
    assert_eq!(
        events,
        [
            words("summary:m1", "Checking", true, false),
            words("summary:m1", "Checking api", true, true),
            tool_start("t1", "bash", json!({"command":"ls"})),
            tool_end("t1", false, "api"),
            words("message:m1", "All ", false, false),
            words("message:m1", "All good.", false, true),
            end(None),
        ]
    );
    let abort = request(&copilot.interrupt().unwrap());
    assert_eq!(
        (&abort["method"], &abort["params"]["sessionId"]),
        (&json!("session.abort"), &json!("c1"))
    );
}

#[test]
fn the_step_for_the_browser_tells_nothing_that_the_agent_typed_or_sent() {
    use super::receipt::{Shown, command_receipt};
    for (command, target, summary) in [
        (
            "kodosi browser open https://example.com/private?code=secret",
            "https://example.com",
            None,
        ),
        (
            "kodosi browser --headers secret fill @e3 private",
            "browser",
            Some("fill"),
        ),
        (
            "kodosi browser batch 'type @e2 private'",
            "browser",
            Some("batch"),
        ),
        ("kodosi browser eval 'private()'", "browser", Some("eval")),
    ] {
        let Shown::Receipt(receipt) = command_receipt(command, None) else {
            panic!("{command} has no step");
        };
        assert_eq!(receipt.target.unwrap().value, target);
        assert_eq!(receipt.text.as_deref(), summary);
    }
}

#[test]
fn marks_keep_old_turns_settled_after_they_let_their_ids_go() {
    let mut marks = Marks::default();
    let hour_ahead = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    let ahead = Uuid::new_v7(Timestamp::from_unix(NoContext, hour_ahead, 0)).to_string();
    marks.settle(&ahead);
    let waiting = Uuid::now_v7().to_string();
    let turns = (0..1100)
        .map(|_| Uuid::now_v7().to_string())
        .collect::<Vec<_>>();
    for turn in &turns {
        marks.settle(turn);
        marks.trim(Some(&waiting));
    }
    assert!(!marks.settled(&waiting));
    marks.trim(None);
    assert!(turns.iter().all(|turn| marks.settled(turn)));
    assert!(!marks.settled(&Uuid::now_v7().to_string()));
}

#[test]
fn an_unchosen_device_follows_the_kept_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(dir.path()).unwrap();
    let mut chat = super::Chat::load(&root);
    assert!(!chat.is_on());
    chat.renew().unwrap();
    let mut restored = super::Chat::load(&root);
    assert!(restored.is_on());
    restored.turn_on(false).unwrap();
    assert!(!super::Chat::load(&root).is_on());
}
