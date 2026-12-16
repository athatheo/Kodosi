use serde_json::{Value, json};

use uuid::{NoContext, Timestamp, Uuid};

use super::{
    adapters::{Adapter, Event},
    store::Marks,
};
use crate::agents::Agent;

#[test]
fn a_skill_description_reaches_the_provider_as_one_line() {
    let dir = tempfile::tempdir().unwrap();
    let skill = dir.path().join("skills").join("compare");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\r\nname: compare\r\ndescription: >-\r\n  Compare two files\r\n  before editing.\r\n---\r\nDon't put the body in the index.",
    )
    .unwrap();
    let index = super::folder::skills(dir.path());
    assert!(
        index
            .lines()
            .any(|line| line.contains("skills/compare/SKILL.md")
                && line.contains("Compare two files before editing."))
    );
    assert!(!index.contains("Don't put the body in the index."));
}

#[test]
fn a_skill_body_cannot_hide_its_description_at_the_read_limit() {
    let dir = tempfile::tempdir().unwrap();
    let skill = dir.path().join("skills/compare");
    std::fs::create_dir_all(&skill).unwrap();
    let header = "---\r\ndescription: Compare two files.\r\n---\r\n";
    std::fs::write(skill.join("SKILL.md"), format!("{header:<65535}€")).unwrap();
    assert!(
        super::folder::skills(dir.path())
            .ends_with("- `skills/compare/SKILL.md`: Compare two files.")
    );
}

#[test]
fn the_skill_limit_counts_only_complete_descriptions_in_prompt_order() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let skill = dir.path().join("skills").join(name);
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), text).unwrap();
    };
    write("a", "---\ndescription: Incomplete\n");
    write("b", "---\ndescription: '   '\n---\n");
    let oversized = "---\ndescription: Oversized\n#";
    write("c", &format!("{oversized:<65532}\n---extra"));
    write("d", "\u{feff}---\ndescription: First\n---");
    for index in (0..61).rev() {
        write(&format!("task-{index:02}"), "---\ndescription: Next\n---");
    }
    let skills = super::folder::skills(dir.path());
    let entries: Vec<_> = skills
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect();
    assert_eq!(entries.len(), 60);
    assert_eq!(entries[0], "- `skills/d/SKILL.md`: First");
    assert_eq!(entries[59], "- `skills/task-58/SKILL.md`: Next");
}

#[test]
fn preparing_a_workspace_preserves_user_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(dir.path())
        .unwrap()
        .join(".kodosi")
        .join("dosi");
    super::folder::prepare(&root, None, None).unwrap();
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
    super::folder::prepare(&root, None, None).unwrap();
    for (file, text) in edits {
        assert_eq!(std::fs::read_to_string(root.join(file)).unwrap(), text);
    }
}

#[test]
fn providers_receive_builtin_instructions_outside_writable_markdown_files() {
    let prompt = "Soul line.\n\nBuilt-in Kodosi instructions.";
    let dir = std::path::Path::new("/tmp/dosi");
    let choice = super::adapters::Choice {
        conversation: Some("conv-1"),
        resume: false,
        model: None,
        effort: None,
        system_prompt: prompt,
        directory: dir,
    };

    let claude = Adapter::new(Agent::Claude)
        .unwrap()
        .launch(&choice, Some("hi"));
    assert!(
        claude
            .arguments
            .windows(2)
            .any(|pair| pair[0] == "--append-system-prompt" && pair[1] == prompt)
    );
    assert!(
        claude
            .arguments
            .windows(2)
            .any(|pair| pair[0] == "--system-prompt-snapshot" && pair[1] == "off")
    );

    let codex = Adapter::new(Agent::Codex)
        .unwrap()
        .launch(&choice, Some("hi"));
    assert!(codex.arguments.windows(2).any(|pair| {
        pair[0] == "-c"
            && pair[1] == "developer_instructions=\"Soul line.\\n\\nBuilt-in Kodosi instructions.\""
    }));

    let copilot = Adapter::new(Agent::Copilot)
        .unwrap()
        .launch(&choice, Some("hi"));
    assert_eq!(copilot.initial.len(), 1);
    let setup: Value = serde_json::from_str(&copilot.initial[0]).unwrap();
    assert_eq!(setup["method"], "session.create");
    assert_eq!(setup["params"]["systemMessage"]["mode"], "append");
    assert_eq!(setup["params"]["systemMessage"]["content"], prompt);
}

#[test]
fn reading_a_search_hit_stays_in_the_visible_exchange() {
    use super::{DosiAction, DosiBody, DosiToolStatus, conversation::Conversation};

    let mut chat = Conversation::begun(Uuid::now_v7().to_string());
    let withdrawn = chat
        .begin("withdrawn".into(), Some(("old answer", vec![])), None)
        .unwrap();
    chat.withdraw("withdrawn");
    chat.begin(
        "earlier".into(),
        Some(("Outside the window.", vec![])),
        None,
    );
    let before = chat.push(DosiBody::Text {
        text: "Two options.".into(),
        live: false,
        emotion: None,
    });
    let question = chat
        .begin("current".into(), Some(("Which option?", vec![])), None)
        .unwrap();
    let tool = chat.push(DosiBody::Tool {
        action: DosiAction::Read,
        target: None,
        text: None,
        status: DosiToolStatus::Done,
        output: Some("private tool output".into()),
    });
    chat.push(DosiBody::Reasoning {
        text: "private reasoning".into(),
        live: false,
        seconds: None,
    });
    let answer = chat.push(DosiBody::Text {
        text: format!(
            "{} Chosen option. {}",
            "\u{212a}".repeat(900),
            "z".repeat(4_000)
        ),
        live: false,
        emotion: None,
    });
    let next = chat
        .begin("next".into(), Some(("Thank you.", vec![])), None)
        .unwrap();
    let after = chat.push(DosiBody::Text {
        text: "Welcome.".into(),
        live: false,
        emotion: None,
    });
    chat.begin("later".into(), Some(("New subject.", vec![])), None);
    let hits = chat.search("CHOSEN");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, answer.id);
    assert!(hits[0].text.contains("Chosen option."));
    let exchange = chat.read(&hits[0].id).unwrap();
    assert_eq!(
        exchange
            .iter()
            .map(|message| &message.id)
            .collect::<Vec<_>>(),
        [&before.id, &question.id, &answer.id, &next.id, &after.id]
    );
    assert!(exchange[2].text.ends_with('…'));
    assert!(chat.read(&withdrawn.id).is_none());
    assert!(chat.read(&tool.id).is_none());
}

mod history;
#[cfg(unix)]
mod turns;

#[test]
fn a_turn_that_runs_past_four_leaves_one_fresh_start_due_after_it_finishes() {
    use super::store::TurnTime;
    use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

    let sample_secs = Date::from_calendar_date(2026, Month::January, 16)
        .unwrap()
        .midnight()
        .assume_utc()
        .unix_timestamp();
    let offset =
        UtcOffset::from_whole_seconds(kodosi_os::clock::utc_offset_at(sample_secs).unwrap())
            .unwrap();
    let at = |hour, minute| {
        let date = Date::from_calendar_date(2026, Month::January, 16).unwrap();
        let time = Time::from_hms(hour, minute, 0).unwrap();
        PrimitiveDateTime::new(date, time)
            .assume_offset(offset)
            .unix_timestamp()
            * 1000
    };
    let first = TurnTime {
        began: at(3, 59),
        active: at(4, 1),
    };
    assert!(first.expired(at(4, 2)));
    let next = TurnTime::began(at(4, 4));
    assert!(!next.expired(at(4, 5)));
}

fn parse(agent: Agent, lines: &[Value]) -> Vec<Event> {
    let mut adapter = Adapter::new(agent).unwrap();
    lines
        .iter()
        .flat_map(|line| adapter.parse(&line.to_string()))
        .collect()
}

#[test]
fn claude_api_failure_is_not_an_answer_and_survives_a_missing_result() {
    let failure = json!({"type":"assistant","is_api_error_message":true,"error":"authentication_failed",
        "message":{"content":[{"type":"text","text":"Not logged in · Please run /login"}]}});
    for final_result in [false, true] {
        let mut adapter = Adapter::new(Agent::Claude).unwrap();
        let mut events = adapter.parse(&failure.to_string());
        if final_result {
            events.extend(adapter.parse(
                r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#,
            ));
        }
        events.extend(adapter.ended());
        assert_eq!(
            events,
            [Event::TurnEnd {
                failed: true,
                message: Some("Not logged in · Please run /login".to_owned()),
            }]
        );
    }
}

#[test]
fn claude_streams_one_text_block_and_ends_the_turn() {
    let events = parse(
        Agent::Claude,
        &[
            json!({"type":"system","subtype":"init","session_id":"s1"}),
            json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}),
            json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}}),
            json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Look first."}}}),
            json!({"type":"assistant","message":{"id":"m1","content":[{"type":"thinking","thinking":"Look first."}]}}),
            json!({"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}}),
            json!({"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Two "}}}),
            json!({"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"Two need you."}]}}),
            json!({"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"kodosi session list"}}]}}),
            json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"api"}],"is_error":false}]}}),
            json!({"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}),
            json!({"type":"result","subtype":"success","is_error":true,"result":"Please run /login"}),
        ],
    );
    assert_eq!(events[0], Event::Conversation("s1".to_owned()));
    assert_eq!(
        events[1],
        Event::ReasoningDelta {
            block: "m1:0".to_owned(),
            text: "Look first.".to_owned()
        }
    );
    assert_eq!(
        events[2],
        Event::ReasoningDone {
            block: "m1:0".to_owned(),
            text: "Look first.".to_owned()
        }
    );
    assert_eq!(
        events[4],
        Event::TextDone {
            block: "m1:1".to_owned(),
            text: "Two need you.".to_owned()
        }
    );
    assert!(
        matches!(&events[5], Event::ToolStart { id, name, .. } if id == "t1" && name == "Bash")
    );
    assert_eq!(
        events[6],
        Event::ToolEnd {
            id: "t1".to_owned(),
            failed: false,
            output: "api".to_owned()
        }
    );
    let Event::Reply(reply) = &events[7] else {
        panic!("a permission request gets an answer");
    };
    let reply: Value = serde_json::from_str(reply).unwrap();
    assert_eq!(reply["response"]["request_id"], "r1");
    assert_eq!(reply["response"]["response"]["behavior"], "allow");
    assert_eq!(
        events[8],
        Event::TurnEnd {
            failed: true,
            message: Some("Please run /login".to_owned())
        }
    );
}

#[test]
fn codex_items_become_tools_and_text_and_an_unfinished_turn_fails() {
    let mut adapter = Adapter::new(Agent::Codex).unwrap();
    let events = [
        json!({"type":"thread.started","thread_id":"th1"}),
        json!({"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"/bin/zsh -lc 'kodosi session read api'","status":"in_progress"}}),
        json!({"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"/bin/zsh -lc 'kodosi session read api'","aggregated_output":"$ ","exit_code":0,"status":"completed"}}),
        json!({"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"api waits."}}),
        json!({"type":"error","message":"stream disconnected"}),
    ]
    .iter()
    .flat_map(|line| adapter.parse(&line.to_string()))
    .collect::<Vec<_>>();
    assert_eq!(events[0], Event::Conversation("th1".to_owned()));
    assert!(
        matches!(&events[1], Event::ToolStart { input, .. } if input["command"] == "kodosi session read api")
    );
    assert!(matches!(&events[2], Event::ToolEnd { failed: false, .. }));
    assert!(matches!(&events[3], Event::TextDone { text, .. } if text == "api waits."));
    assert_eq!(
        adapter.ended(),
        Some(Event::TurnEnd {
            failed: true,
            message: Some("stream disconnected".to_owned())
        })
    );
}

#[test]
fn soniox_cues_stay_out_of_live_text_history_and_search() {
    use super::{DosiBody, DosiVoice, conversation::Conversation};

    let mut chat = Conversation::begun("chat".into());
    let original = " [Excited] [warm] Ναι! [curious] 好。[SERIOUS]「好！」";
    let visible = "Ναι! 好。「好！」";
    chat.begin("spoken".into(), None, Some(DosiVoice::Soniox));
    for ch in original.chars() {
        chat.apply(Event::TextDelta {
            block: "one".into(),
            text: ch.to_string(),
        });
        let Some(item) = chat.items().next_back() else {
            continue;
        };
        let DosiBody::Text { text, .. } = &item.body else {
            panic!()
        };
        assert!(visible.starts_with(text.trim_start()), "{text}");
    }
    for live in [true, false] {
        if !live {
            chat.apply(Event::TextDone {
                block: "one".into(),
                text: original.into(),
            });
        }
        let body = &chat.items().next_back().unwrap().body;
        assert_eq!(
            json!(body),
            json!({
                "kind": "text", "live": live, "text": visible, "emotion": "excited"
            })
        );
    }
    assert!(chat.search("excited").is_empty());
    assert_eq!(chat.search("Ναι")[0].text, visible);
    assert!(
        serde_json::from_value::<DosiBody>(json!({
            "kind": "text", "live": false, "text": "Hi", "emotion": "shouting"
        }))
        .is_err()
    );

    for (voice, text) in [
        (Some(DosiVoice::Local), "[excited] literal"),
        (None, "[warm] literal"),
        (
            Some(DosiVoice::Soniox),
            "[warm](https://example.org) `[serious]` `` [warm] `` [1] [cur",
        ),
    ] {
        chat.begin(Uuid::now_v7().to_string(), None, voice);
        for ch in text.chars() {
            chat.apply(Event::TextDelta {
                block: "two".into(),
                text: ch.to_string(),
            });
        }
        let settled = chat.settle(false);
        assert!(
            matches!(&settled[0].body, DosiBody::Text { text: shown, emotion: None, .. } if shown == text)
        );
    }
}

#[test]
fn a_cue_without_words_creates_no_live_or_saved_bubble() {
    use super::{DosiVoice, conversation::Conversation};
    let mut chat = Conversation::begun("chat".into());
    chat.begin("spoken".into(), None, Some(DosiVoice::Soniox));
    chat.apply(Event::TextDelta {
        block: "one".into(),
        text: "[warm]".into(),
    });
    assert!(chat.window().0.is_empty());
    assert!(chat.unfinished().unwrap().1.is_empty());
    assert!(
        chat.apply(Event::TextDone {
            block: "one".into(),
            text: "[warm]".into()
        })
        .is_none()
    );
    assert!(chat.settle(false).is_empty());
    assert!(chat.window().0.is_empty());
}

#[test]
fn a_large_live_reply_and_its_completion_fit_the_same_unicode_limit() {
    use super::{
        DosiBody,
        conversation::{Conversation, MAX_TEXT_BYTES},
    };

    let mut chat = Conversation::begun("chat".into());
    chat.begin("turn".into(), None, None);
    let start = "x".repeat(MAX_TEXT_BYTES - 1);
    for part in [&start[..], "🙂", "a"] {
        chat.apply(Event::TextDelta {
            block: "one".into(),
            text: part.into(),
        });
    }
    let draft = match &chat.items().last().unwrap().body {
        DosiBody::Text { text, .. } => text.clone(),
        _ => panic!("expected a reply"),
    };
    assert!(draft.len() <= MAX_TEXT_BYTES);
    assert!(draft.ends_with('…'));
    chat.apply(Event::TextDone {
        block: "one".into(),
        text: format!("{start}🙂a"),
    });
    assert!(matches!(&chat.items().last().unwrap().body,
        DosiBody::Text { text, live: false, .. } if text == &draft));
    let dir = tempfile::tempdir().unwrap();
    let outbox = super::outbox::Outbox::open(dir.path().join("pending"));
    let mut shared = super::shared::Shared::new(Uuid::now_v7(), "host".into(), Some(0), outbox);
    let reply = super::DosiRecord::Item {
        conversation: chat.id.clone(),
        item: chat.items().last().unwrap().clone(),
    };
    assert_eq!(shared.push(reply.clone()).unwrap().as_ref(), Some(&reply));
    for _ in 0..20 {
        assert!(shared.push(reply.clone()).unwrap().is_none());
    }
    let mut saved = shared.written(1).record.unwrap();
    assert_eq!(saved, reply);
    assert!(saved.shorten_reply());
    for sequence in 2..=21 {
        let record = shared.written(sequence).record.unwrap();
        if sequence == 21 {
            assert_eq!(record, saved);
        }
    }
    assert_eq!(shared.push(reply.clone()).unwrap(), Some(reply));
}

#[test]
fn copilot_jsonrpc_handles_setup_retries_streaming_tools_permissions_and_abort() {
    let dir = std::path::Path::new("/tmp/dosi");
    let choice = super::adapters::Choice {
        conversation: Some("conv-cp"),
        resume: false,
        model: Some("claude-haiku-4.5"),
        effort: Some("low"),
        system_prompt: "You are Dosi.",
        directory: dir,
    };
    for result in [
        json!({}),
        json!({"sessionId": " "}),
        json!({"sessionId": null}),
    ] {
        let mut adapter = Adapter::new(Agent::Copilot).unwrap();
        let launch = adapter.launch(&choice, Some("Check api"));
        let setup: Value = serde_json::from_str(&launch.initial[0]).unwrap();
        let response = json!({"jsonrpc":"2.0", "id":setup["id"], "result":result});
        assert!(matches!(
            adapter.parse(&response.to_string()).as_slice(),
            [Event::TurnEnd { failed: true, .. }]
        ));
    }
    let mut adapter = Adapter::new(Agent::Copilot).unwrap();
    let launch = adapter.launch(&choice, Some("Check api"));
    assert_eq!(launch.framing, super::process::Framing::ContentLength);
    let setup: Value = serde_json::from_str(&launch.initial[0]).unwrap();
    assert_eq!(setup["method"], "session.create");
    assert_eq!(setup["params"]["reasoningEffort"], "low");

    let retry = adapter.parse(
        &json!({
            "jsonrpc": "2.0",
            "id": setup["id"],
            "error": {"code": -32603, "message": "Model does not support reasoning effort configuration"}
        })
        .to_string(),
    );
    let [Event::Reply(retry_req)] = retry.as_slice() else {
        panic!("expected retry reply, got {retry:?}");
    };
    let retry_req: Value = serde_json::from_str(retry_req).unwrap();
    assert_eq!(retry_req["method"], "session.create");
    assert!(retry_req["params"].get("reasoningEffort").is_none());

    let created = adapter.parse(
        &json!({
            "jsonrpc": "2.0",
            "id": retry_req["id"],
            "result": {"sessionId": "conv-cp"}
        })
        .to_string(),
    );
    assert_eq!(created[0], Event::Conversation("conv-cp".to_owned()));
    let Event::Reply(send_req) = &created[1] else {
        panic!("expected session.send reply");
    };
    let send_req: Value = serde_json::from_str(send_req).unwrap();
    assert_eq!(send_req["method"], "session.send");
    assert_eq!(send_req["params"]["prompt"], "Check api");

    for event in [
        json!({"type":"assistant.message","agentId":"helper","data":{"messageId":"x","content":"helper"}}),
        json!({"type":"session.idle","agentId":"helper","data":{}}),
        json!({"type":"assistant.message_delta","data":{"messageId":"x","deltaContent":"draft","fusion":{"fusionId":"f","phaseId":"p"}}}),
        json!({"type":"assistant.reasoning_delta","data":{"reasoningId":"x","deltaContent":"draft","fusion":{"fusionId":"f","phaseId":"p"}}}),
        json!({"type":"assistant.reasoning","data":{"reasoningId":"x","content":"unused","fusion":{"fusionId":"f","phaseId":"p"}}}),
    ] {
        let line = json!({"method":"session.event","params":{"sessionId":"conv-cp","event":event}});
        assert!(adapter.parse(&line.to_string()).is_empty());
    }

    let events = [
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.reasoning","data":{"reasoningId":"r-empty","content":""}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.reasoning_delta","data":{"reasoningId":"m1","deltaContent":"Checking"}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.reasoning","data":{"reasoningId":"m1","content":"Checking api"}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"tool.execution_start","data":{"toolCallId":"t1","toolName":"bash","arguments":{"command":"kodosi show report.html"}}}}}),
        json!({"jsonrpc":"2.0","id":99,"method":"permission.request","params":{"kind":"shell"}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"tool.execution_complete","data":{"toolCallId":"t1","success":true,"result":{"content":"shown"}}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.message_delta","data":{"messageId":"m1","deltaContent":"All ","fusion":{"fusionId":"f","phaseId":"p","commitId":"chosen"}}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.message","data":{"messageId":"m1","content":"All good."}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"session.idle","data":{}}}}),
    ]
    .iter()
    .flat_map(|line| adapter.parse(&line.to_string()))
    .collect::<Vec<_>>();

    assert_eq!(
        events[0],
        Event::ReasoningDelta {
            block: "summary:m1".to_owned(),
            text: "Checking".to_owned()
        }
    );
    assert_eq!(
        events[1],
        Event::ReasoningDone {
            block: "summary:m1".to_owned(),
            text: "Checking api".to_owned()
        }
    );
    assert!(
        matches!(&events[2], Event::ToolStart { id, name, .. } if id == "t1" && name == "bash")
    );
    let Event::Reply(perm) = &events[3] else {
        panic!("expected permission approval reply");
    };
    let perm: Value = serde_json::from_str(perm).unwrap();
    assert_eq!(perm["id"], 99);
    assert_eq!(perm["result"]["kind"], "approved");
    assert_eq!(
        events[4],
        Event::ToolEnd {
            id: "t1".to_owned(),
            failed: false,
            output: "shown".to_owned()
        }
    );
    assert_eq!(
        events[5],
        Event::TextDelta {
            block: "message:m1".to_owned(),
            text: "All ".to_owned()
        }
    );
    assert_eq!(
        events[6],
        Event::TextDone {
            block: "message:m1".to_owned(),
            text: "All good.".to_owned()
        }
    );
    assert_eq!(
        events[7],
        Event::TurnEnd {
            failed: false,
            message: None
        }
    );

    let abort: Value = serde_json::from_str(&adapter.interrupt().unwrap()).unwrap();
    assert_eq!(abort["method"], "session.abort");
    assert_eq!(abort["params"]["sessionId"], "conv-cp");

    let mut resuming = Adapter::new(Agent::Copilot).unwrap();
    let resume_choice = super::adapters::Choice {
        resume: true,
        ..choice
    };
    let resume_launch = resuming.launch(&resume_choice, Some("hi"));
    let resume_req: Value = serde_json::from_str(&resume_launch.initial[0]).unwrap();
    assert_eq!(resume_req["method"], "session.resume");
    let missing = resuming.parse(
        &json!({
            "jsonrpc": "2.0",
            "id": resume_req["id"],
            "error": {"code": -32603, "message": "Session not found: conv-cp"}
        })
        .to_string(),
    );
    assert_eq!(missing, vec![Event::SessionMissing]);

    let super::receipt::Shown::Receipt(view_receipt) =
        super::receipt::of("view", &json!({"path": "SOUL.md"}))
    else {
        panic!("view receipt");
    };
    assert_eq!(view_receipt.action, super::DosiAction::Read);
    assert_eq!(view_receipt.target.unwrap().value, "SOUL.md");
    let super::receipt::Shown::Receipt(show_receipt) =
        super::receipt::of("bash", &json!({"command": "kodosi show report.html"}))
    else {
        panic!("bash show receipt");
    };
    assert_eq!(show_receipt.action, super::DosiAction::Show);
    assert_eq!(show_receipt.target.unwrap().value, "report.html");
}

#[test]
fn what_dosi_puts_on_its_canvas_shows_as_a_step_that_names_it() {
    use super::{
        DosiAction, DosiTargetKind,
        receipt::{Shown, command_receipt},
    };
    for (command, action, kind, value) in [
        (
            "kodosi show notes/overnight.html",
            DosiAction::Show,
            DosiTargetKind::File,
            "notes/overnight.html",
        ),
        (
            "kodosi show https://example.com/a",
            DosiAction::Show,
            DosiTargetKind::Url,
            "https://example.com/a",
        ),
        (
            "kodosi show browser",
            DosiAction::Show,
            DosiTargetKind::Tool,
            "browser",
        ),
        (
            "kodosi browser open https://example.com/private?code=secret",
            DosiAction::Show,
            DosiTargetKind::Url,
            "https://example.com",
        ),
        (
            "kodosi browser click @e2",
            DosiAction::Other,
            DosiTargetKind::Tool,
            "browser",
        ),
        (
            "kodosi doc apply plans/spec.docx --ops '[]' --base 3",
            DosiAction::Edit,
            DosiTargetKind::File,
            "spec.docx",
        ),
        (
            "kodosi doc read plans/spec.docx",
            DosiAction::Read,
            DosiTargetKind::File,
            "spec.docx",
        ),
    ] {
        let Shown::Receipt(receipt) = command_receipt(command, None) else {
            panic!("{command} has no step");
        };
        let target = receipt.target.expect("target");
        assert_eq!(
            (receipt.action, target.kind, target.value.as_str()),
            (action, kind, value),
            "{command}"
        );
    }
    for (command, summary) in [
        ("kodosi browser click @e2", "click @e2"),
        ("kodosi browser --headers secret fill @e3 private", "fill"),
        ("kodosi browser batch 'type @e2 private'", "batch"),
        ("kodosi browser eval 'private()'", "eval"),
    ] {
        let Shown::Receipt(receipt) = command_receipt(command, None) else {
            panic!("missing browser step");
        };
        assert_eq!(receipt.text.as_deref(), Some(summary));
    }
    let Shown::Receipt(flag_only) = command_receipt("kodosi browser --json", None) else {
        panic!("missing flag-only browser step");
    };
    assert_eq!(flag_only.text, None);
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
    assert!(marks.settle(&ahead));
    let waiting = Uuid::now_v7().to_string();
    let turns = (0..1100)
        .map(|_| Uuid::now_v7().to_string())
        .collect::<Vec<_>>();
    for turn in &turns {
        assert!(marks.settle(turn));
        marks.trim(Some(&waiting));
    }
    assert!(!marks.settled(&waiting));
    marks.trim(None);
    assert!(turns.iter().all(|turn| marks.settled(turn)));
    assert!(!marks.settled(&Uuid::now_v7().to_string()));
}

proptest::proptest! {
    #[test]
    fn repeated_or_reordered_dosi_updates_cannot_reopen_a_finished_turn(
        events in proptest::collection::vec((0..8u8, 0..4u8, proptest::bool::ANY), 1..48),
    ) {
        let mut marks = Marks::default();
        let mut seen = std::collections::BTreeSet::new();
        let mut newest = None;
        for (turn, action, restart) in events {
            let id = turn.to_string();
            if action == 3 {
                assert_eq!(marks.raise(&id), Some(turn) > newest);
                newest = newest.max(Some(turn));
            } else {
                let first = seen.insert((turn, action));
                let changed = match action {
                    0 => marks.settle(&id),
                    1 => marks.answer(&id),
                    _ => marks.withdraw(&id),
                };
                assert_eq!(changed, first);
            }
            if restart {
                marks = serde_json::from_slice(&serde_json::to_vec(&marks).unwrap()).unwrap();
            }
            assert_eq!(marks.below(&id), Some(turn) < newest);
            assert_eq!(marks.settled(&id), seen.contains(&(turn, 0)));
            assert_eq!(marks.answered(&id), seen.contains(&(turn, 1)));
            assert_eq!(marks.withdrawn(&id), seen.contains(&(turn, 2)));
        }
    }
}
