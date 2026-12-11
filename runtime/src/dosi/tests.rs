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
    let prompt = super::folder::system_prompt(dir.path(), "", "");
    assert!(prompt.contains("`skills/compare/SKILL.md`: Compare two files before editing."));
    assert!(!prompt.contains("Don't put the body in the index."));
    assert!(prompt.contains("independent personal assistant inside Kodosi"));
}

#[test]
fn prepare_seeds_workspace_files_without_overwriting_user_edits_and_migrates_legacy_agents() {
    let dir = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(dir.path())
        .unwrap()
        .join(".kodosi")
        .join("dosi");
    std::fs::create_dir_all(&root).unwrap();
    let legacy = "# Dosi\n\nOld text\n\n# Kodosi CLI reference for Dosi\n";
    std::fs::write(root.join("AGENTS.md"), legacy).unwrap();

    super::folder::prepare(
        &root,
        Some(super::folder::DEFAULT_SOUL),
        Some(super::folder::DEFAULT_MEMORY),
    )
    .unwrap();

    let agents = std::fs::read_to_string(root.join("AGENTS.md")).unwrap();
    assert_eq!(agents, super::folder::DEFAULT_AGENTS);
    assert_eq!(
        std::fs::read_to_string(root.join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("SOUL.md")).unwrap(),
        super::folder::DEFAULT_SOUL
    );
    assert_eq!(
        std::fs::read_to_string(root.join("MEMORY.md")).unwrap(),
        super::folder::DEFAULT_MEMORY
    );
    let index = super::folder::skills(&root);
    for bundled in [
        "kodosi",
        "kodosi-canvas",
        "kodosi-documents",
        "kodosi-dosi",
        "kodosi-call-notes",
        "kodosi-end-of-day",
        "kodosi-hand-off",
        "kodosi-morning-brief",
        "kodosi-review-session",
        "kodosi-tidy-up",
    ] {
        let path = format!("skills/{bundled}/SKILL.md");
        assert!(
            index.contains(&format!("`{path}`: ")),
            "missing from skill index: {path}"
        );
        let file = std::fs::read_to_string(root.join(&path)).unwrap();
        let (_, body) = file.split_once("\n---\n").unwrap();
        assert!(!body.trim().is_empty(), "empty guide: {path}");
    }

    // User edits to AGENTS.md and CLAUDE.md are never overwritten by later prepares.
    std::fs::write(root.join("AGENTS.md"), "# My custom workspace\n").unwrap();
    std::fs::write(root.join("CLAUDE.md"), "@AGENTS.md\nCustom Claude note.\n").unwrap();
    super::folder::prepare(
        &root,
        Some(super::folder::DEFAULT_SOUL),
        Some(super::folder::DEFAULT_MEMORY),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("AGENTS.md")).unwrap(),
        "# My custom workspace\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\nCustom Claude note.\n"
    );
}

#[test]
fn providers_receive_builtin_instructions_outside_writable_markdown_files() {
    let prompt = "Soul line.\n\nBuilt-in Kodosi instructions.";
    let choice = super::adapters::Choice {
        conversation: Some("conv-1"),
        resume: false,
        model: None,
        effort: None,
        system_prompt: prompt,
    };

    let claude = Adapter::new(Agent::Claude).unwrap().launch(&choice, "hi");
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

    let codex = Adapter::new(Agent::Codex).unwrap().launch(&choice, "hi");
    assert!(codex.arguments.windows(2).any(|pair| {
        pair[0] == "-c"
            && pair[1] == "developer_instructions=\"Soul line.\\n\\nBuilt-in Kodosi instructions.\""
    }));
}

#[test]
fn reading_a_search_hit_stays_in_the_visible_exchange() {
    use super::{DosiAction, DosiBody, DosiToolStatus, conversation::Conversation};

    let mut chat = Conversation::begun(Uuid::now_v7().to_string());
    let withdrawn = chat
        .begin("withdrawn".into(), Some(("old answer", vec![])))
        .unwrap();
    chat.withdraw("withdrawn");
    chat.begin("earlier".into(), Some(("Outside the window.", vec![])));
    let before = chat.push(DosiBody::Text {
        text: "Two options.".into(),
        live: false,
    });
    let question = chat
        .begin("current".into(), Some(("Which option?", vec![])))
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
    });
    let next = chat
        .begin("next".into(), Some(("Thank you.", vec![])))
        .unwrap();
    let after = chat.push(DosiBody::Text {
        text: "Welcome.".into(),
        live: false,
    });
    chat.begin("later".into(), Some(("New subject.", vec![])));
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
            "kodosi browser open https://example.com",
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
