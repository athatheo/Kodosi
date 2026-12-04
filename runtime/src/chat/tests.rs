use serde_json::{Value, json};

use super::{
    agent::{Agent, Places, Stop},
    antigravity::Antigravity,
    claude::Claude,
    codex::Codex,
    copilot::Copilot,
    room::{Asked, ChatHandle, Job},
    state::Chat,
    *,
};

macro_rules! record {
    ($name:literal) => {
        include_str!(concat!("fixtures/claude/", $name, ".jsonl"))
    };
}

macro_rules! codex {
    ($name:literal) => {
        include_str!(concat!("fixtures/codex/", $name, ".jsonl"))
    };
}

macro_rules! copilot {
    ($name:literal) => {
        include_str!(concat!("fixtures/copilot/", $name, ".jsonl"))
    };
}

macro_rules! antigravity {
    ($name:literal) => {
        include_str!(concat!("fixtures/antigravity/", $name, ".jsonl"))
    };
}

struct Play {
    chat: Chat,
    agent: Box<dyn Agent>,
    view: ChatSnapshot,
    changes: Vec<ChatChange>,
    calls: Vec<Value>,
    answers_by: Option<ChatPerson>,
}

impl Default for Play {
    fn default() -> Self {
        let mut play = Self::new(Box::new(Claude::default()));
        play.take(&json!({"k": "cwd", "cwd": "/home/sam/shop"}));
        play
    }
}

impl Play {
    fn new(agent: Box<dyn Agent>) -> Self {
        Self::at_home(agent, "/home/sam")
    }

    fn at_home(agent: Box<dyn Agent>, home: &str) -> Self {
        Self {
            chat: Chat::at_home(Some(home.to_owned())),
            agent,
            view: ChatSnapshot::default(),
            changes: Vec::new(),
            calls: Vec::new(),
            answers_by: None,
        }
    }

    fn codex(records: &[&str], answers: &[ChatAnswer]) -> Self {
        let mut play = Self::new(Box::new(Codex::default()));
        play.answers_by = Some(sam());
        play.more(codex!("start"), &[]);
        let records = records.join("");
        play.more(&records, answers);
        play
    }

    fn antigravity(record: &str, answers: &[ChatAnswer]) -> Self {
        let mut play = Self::at_home(Box::new(Antigravity::default()), "/home/ana");
        play.answers_by = Some(sam());
        play.more(record, answers);
        play
    }

    fn copilot(record: &str, answers: &[ChatAnswer]) -> Self {
        let mut play = Self::new(Box::new(Copilot::default()));
        play.more(copilot!("start"), &[]);
        play.more(record, answers);
        play
    }

    fn of(record: &str, answers: &[ChatAnswer]) -> Self {
        let mut play = Self::default();
        play.more(record, answers);
        play
    }

    fn more(&mut self, record: &str, answers: &[ChatAnswer]) {
        self.agent.back(&mut self.chat);
        let mut answers = answers.iter();
        for line in record.lines() {
            let line: Value = serde_json::from_str(line).expect("a line of the record");
            if let Some(text) = line.get("prompt").and_then(Value::as_str) {
                self.chat
                    .queue(text.to_owned(), self.answers_by.clone(), Vec::new());
            }
            if line.get("stop").is_some() {
                self.stop();
            }
            match line.get("answer") {
                Some(recorded) => {
                    let ask = recorded["ask"].as_str().expect("the question");
                    let answer = answers.next().expect("an answer for each question");
                    let decision = self
                        .agent
                        .decision(ask, answer, self.answers_by.as_ref())
                        .expect("a decision");
                    assert_eq!(decision, recorded["decision"]);
                    self.agent.answered(&mut self.chat, ask, &decision);
                }
                None if line.get("k").is_some() => self.take(&line),
                None => {}
            }
            if matches!(self.agent.name(), Codex::NAME | Antigravity::NAME) {
                let calls = self.agent.commands(&mut self.chat);
                self.calls.extend(calls);
            }
            self.follow();
        }
        assert!(answers.next().is_none(), "an answer had no question");
    }

    fn stop(&mut self) {
        match self.agent.stop(&self.chat) {
            Stop::Command(command) => self.calls.push(command),
            Stop::Decisions(decisions) => {
                for (ask, decision) in decisions {
                    self.agent.answered(&mut self.chat, &ask, &decision);
                }
                self.calls.extend(self.agent.commands(&mut self.chat));
            }
            Stop::Nothing => {}
        }
    }

    fn take(&mut self, event: &Value) {
        self.agent.apply(&mut self.chat, event);
        self.follow();
    }

    fn follow(&mut self) {
        let Some(update) = self.chat.take() else {
            return;
        };
        assert_eq!(update.revision, self.view.revision + 1);
        self.view.revision = update.revision;
        for change in &update.changes {
            match change {
                ChatChange::Item { item } => {
                    match self.view.items.iter_mut().find(|known| known.id == item.id) {
                        Some(known) => *known = item.clone(),
                        None => self.view.items.push(item.clone()),
                    }
                }
                ChatChange::Text { id, text: more } => {
                    let item = self.view.items.iter_mut().find(|item| &item.id == id);
                    let Some(ChatBody::Text { text, .. }) = item.map(|item| &mut item.body) else {
                        panic!("more text for an item that is no answer");
                    };
                    text.push_str(more);
                }
                ChatChange::Remove { id } => self.view.items.retain(|item| &item.id != id),
                ChatChange::Asks { asks } => self.view.asks.clone_from(asks),
                ChatChange::Queued { queued } => self.view.queued.clone_from(queued),
                ChatChange::Tasks { tasks } => self.view.tasks.clone_from(tasks),
                ChatChange::Commands { commands } => self.view.commands.clone_from(commands),
                ChatChange::Settings { settings } => self.view.settings.clone_from(settings),
                ChatChange::Peers { peers } => self.view.peers.clone_from(peers),
                ChatChange::Facts { facts } => self.view.facts = (**facts).clone(),
                ChatChange::State { state, now } => {
                    self.view.state = *state;
                    self.view.now.clone_from(now);
                }
                ChatChange::Reset => {
                    self.view.items.clear();
                    self.view.asks.clear();
                    self.view.tasks.clear();
                }
            }
        }
        assert_eq!(
            self.view,
            self.chat.snapshot(),
            "the viewer has another chat"
        );
        self.changes.extend(update.changes);
    }

    fn tools(&self) -> Vec<&ChatTool> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Tool { tool } => Some(&**tool),
                _ => None,
            })
            .collect()
    }

    fn people(&self) -> Vec<&str> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Person { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn answers(&self) -> Vec<&str> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn ends(&self) -> Vec<TurnEnd> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Turn { end, .. } => Some(*end),
                _ => None,
            })
            .collect()
    }
}

fn line(sign: ChangeSign, text: &str) -> ChangeLine {
    ChangeLine {
        sign,
        text: text.to_owned(),
    }
}

fn places(folder: Option<&str>, home: &str) -> Places {
    let mut chat = Chat::at_home(Some(home.to_owned()));
    chat.change_facts(|facts| facts.folder = folder.map(str::to_owned));
    Places::of(&chat)
}

#[test]
fn a_file_shows_its_name_in_the_agents_folder_and_its_place_elsewhere() {
    let places = places(Some("/home/sam/shop"), "/home/sam");

    for (path, shown) in [
        ("/home/sam/shop/prices.json", "prices.json"),
        ("/home/sam/shop/data/prices.json", "prices.json"),
        ("data/prices.json", "prices.json"),
        (
            "/home/sam/Repos/Kodosi/prices.json",
            "~/Repos/Kodosi/prices.json",
        ),
        ("/home/sam/shop-old/prices.json", "~/shop-old/prices.json"),
        ("/home/sam/shop/../other/prices.json", "~/other/prices.json"),
        ("../other/prices.json", "~/other/prices.json"),
        ("/home/samuel/prices.json", "/home/samuel/prices.json"),
        ("/etc/hosts", "/etc/hosts"),
    ] {
        assert_eq!(places.file(path), shown, "{path}");
    }
}

#[test]
fn always_gives_the_agent_its_own_offer_and_the_next_call_asks_nothing() {
    let play = Play::of(record!("always"), &[ChatAnswer::Always]);

    let asked = play
        .changes
        .iter()
        .filter(|change| matches!(change, ChatChange::Asks { asks } if !asks.is_empty()))
        .count();
    assert_eq!(asked, 1, "only the first call asked");
    assert_eq!(
        play.tools()
            .iter()
            .map(|tool| tool.state)
            .collect::<Vec<_>>(),
        [ToolState::Done, ToolState::Done]
    );
    assert_eq!(play.answers(), ["27.28", "27.28"]);
}

#[test]
fn a_plan_waits_for_approval_and_a_refusal_without_words_stops_the_turn() {
    let approval = ChatAnswer::Plan {
        choice: PlanChoice::Ask,
    };
    let play = Play::of(
        record!("plan"),
        &[approval, ChatAnswer::Deny { text: None }],
    );

    let planned = play.changes.iter().any(|change| {
        matches!(change, ChatChange::Asks { asks } if asks.iter().any(|ask| {
            matches!(&ask.body, AskBody::Plan { text, choices } if text.starts_with("# Add a discount field")
                && choices == &[PlanChoice::Auto, PlanChoice::Ask])
        }))
    });
    assert!(planned, "the plan showed for approval");
    let [proposal, write] = play.tools()[..] else {
        panic!(
            "the search for a tool, the file of the plan and the call that the agent did not finish are no items"
        );
    };
    assert_eq!(
        (proposal.kind, proposal.state),
        (ToolKind::Plan, ToolState::Done)
    );
    assert_eq!(
        (write.kind, write.state),
        (ToolKind::Write, ToolState::Denied)
    );
    assert_eq!(write.target, "items.json");
    assert_eq!(play.view.facts.mode, Some(ChatMode::Ask));
    assert_eq!(play.view.asks, [] as [ChatAsk; 0]);
    assert_eq!(play.view.state, ChatState::Idle);
}

#[test]
fn a_message_goes_to_claude_code_while_it_works_and_a_command_waits_for_its_turn() {
    let mut play = Play::of(record!("text"), &[]);
    play.take(&json!({"k": "turn"}));
    play.chat
        .queue("Also count the pens.".to_owned(), Some(sam()), Vec::new());
    play.chat
        .queue("/compact".to_owned(), Some(sam()), Vec::new());
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 1, "text": "Also count the pens."})],
        "Claude Code keeps the message for its next turn"
    );
    play.follow();
    assert_eq!(play.view.queued[0].given, Some(ChatGiven::Turn));
    assert_eq!(play.view.queued[1].given, None, "the command still waits");

    play.take(&json!({"k": "turnEnd", "reason": "answer"}));
    assert!(
        play.agent.commands(&mut play.chat).is_empty(),
        "the command waits for the message before it"
    );
    play.take(&json!({"k": "turn"}));
    play.take(&json!({
        "k": "row",
        "door": "prompt",
        "origin": {"kind": "plugin", "name": "kodosi", "asUser": true},
        "uuid": "0b6f1c2a-7d3e-4f58-9a61-2c4b8e9d0f13",
        "content": [{"type": "text", "text": "Also count the pens."}],
    }));
    play.take(&json!({"k": "turnEnd", "reason": "answer"}));
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 2, "text": "/compact"})]
    );
}

#[test]
fn a_picture_reaches_codex_and_copilot_as_their_own_and_shows_with_the_words() {
    let file = "/run/kodosi/pictures/t/picture-0a1b2c3d4e5f6a7b.png";
    let shown = [ChatPicture {
        name: "picture-0a1b2c3d4e5f6a7b.png".to_owned(),
        ..ChatPicture::default()
    }];
    let mut codex = Play::codex(&[codex!("first")], &[]);
    codex.chat.queue(
        "What is on it?".to_owned(),
        Some(sam()),
        vec![file.to_owned()],
    );
    let start = codex.agent.commands(&mut codex.chat);
    assert_eq!(
        start[0]["p"]["input"],
        json!([
            {"type": "text", "text": "What is on it?", "text_elements": []},
            {"type": "localImage", "path": file},
        ])
    );
    codex.follow();
    assert_eq!(codex.view.queued[0].pictures, shown);

    let mut copilot = Play::copilot(copilot!("always"), &[ChatAnswer::Always]);
    copilot.chat.queue(
        "What is on it?".to_owned(),
        Some(sam()),
        vec![file.to_owned()],
    );
    assert_eq!(
        copilot.agent.commands(&mut copilot.chat)[0]["pictures"],
        json!([file])
    );
    copilot.take(&json!({
        "k": "event",
        "type": "user.message",
        "data": {"content": "What is on it?", "attachments": [{"type": "file", "path": file}]},
    }));
    let Some(ChatBody::Person { pictures, .. }) = copilot.view.items.last().map(|item| &item.body)
    else {
        panic!("the person's message");
    };
    assert_eq!(pictures, &shown);
}

#[test]
fn a_picture_reaches_antigravity_as_its_own_and_shows_with_the_words() {
    use base64::Engine as _;

    let folder = tempfile::tempdir().expect("a folder");
    let bytes = b"\x89PNG\r\n\x1a\nstripes".to_vec();
    let file = folder.path().join("picture-0a1b2c3d4e5f6a7b.png");
    std::fs::write(&file, &bytes).expect("the picture");
    let mut play = Play::antigravity(
        antigravity!("allow"),
        &[ChatAnswer::Allow, ChatAnswer::Allow],
    );

    play.chat.queue(
        "What is on it?".to_owned(),
        Some(sam()),
        vec![file.to_string_lossy().into_owned()],
    );
    let commands = play.agent.commands(&mut play.chat);
    let prompt = commands
        .iter()
        .find(|command| command["m"] == "session/prompt")
        .expect("a prompt");
    assert_eq!(
        prompt["p"]["prompt"],
        json!([
            {"type": "text", "text": "What is on it?"},
            {
                "type": "image",
                "mimeType": "image/png",
                "data": base64::engine::general_purpose::STANDARD.encode(&bytes),
            },
        ])
    );
    play.take(&json!({
        "k": "note",
        "m": "session/update",
        "p": {
            "sessionId": "ab05ead0-ed08-43b7-b547-d2d6bc449422",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "Stripes."},
            },
        },
    }));
    let person = play
        .view
        .items
        .iter()
        .rev()
        .find_map(|item| match &item.body {
            ChatBody::Person { text, pictures, .. } => Some((text.as_str(), pictures.as_slice())),
            _ => None,
        });
    assert_eq!(
        person,
        Some((
            "What is on it?",
            &[ChatPicture {
                name: "picture-0a1b2c3d4e5f6a7b.png".to_owned(),
                ..ChatPicture::default()
            }][..]
        ))
    );
}

fn events(record: &str) -> Vec<Value> {
    record
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line of the record"))
        .collect()
}

fn kept(number: u64) -> (Value, ChatPicture) {
    let name = format!("picture-{number:016x}.png");
    (
        json!({"name": name, "width": 640, "height": 480}),
        ChatPicture {
            name,
            width: 640,
            height: 480,
        },
    )
}

fn pictures_of_call(view: &ChatSnapshot, name: &str) -> Vec<ChatPicture> {
    view.items
        .iter()
        .find_map(|item| match &item.body {
            ChatBody::Tool { tool } if tool.name == name => Some(tool.pictures.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the call {name}"))
}

fn shown_pictures(view: &ChatSnapshot) -> Vec<(Vec<ChatPicture>, String)> {
    view.items
        .iter()
        .filter_map(|item| match &item.body {
            ChatBody::Pictures { pictures, text } => Some((pictures.clone(), text.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn copilot_shows_what_a_tool_gave_it_in_the_call_and_what_it_made_for_the_person_apart() {
    let (viewed, viewed_picture) = kept(1);
    let (drawn, drawn_picture) = kept(2);
    let (addressed, addressed_picture) = kept(3);
    let mut play = Play::copilot(copilot!("always"), &[ChatAnswer::Always]);
    for (call, name, arguments, picture, shown) in [
        (
            "c1",
            "view",
            json!({"path": "/home/sam/shop/shot.png"}),
            viewed,
            false,
        ),
        (
            "c2",
            "image_generation",
            json!({"prompt": "a red fox in the snow"}),
            drawn,
            false,
        ),
        ("c3", "browser_screenshot", json!({}), addressed, true),
    ] {
        play.take(&json!({
            "k": "event",
            "type": "tool.execution_start",
            "data": {"toolCallId": call, "toolName": name, "arguments": arguments},
        }));
        play.take(&json!({
            "k": "event",
            "type": "tool.execution_complete",
            "data": {
                "toolCallId": call,
                "success": true,
                "result": {"content": "Done."},
                "pictures": [{"picture": picture, "shown": shown}],
            },
        }));
    }

    assert_eq!(pictures_of_call(&play.view, "view"), [viewed_picture]);
    assert_eq!(pictures_of_call(&play.view, "image_generation"), []);
    assert_eq!(pictures_of_call(&play.view, "browser_screenshot"), []);
    assert_eq!(
        shown_pictures(&play.view),
        [
            (vec![drawn_picture], "a red fox in the snow".to_owned()),
            (vec![addressed_picture], String::new()),
        ]
    );
}

#[test]
fn claude_code_shows_a_picture_of_a_prompt_and_those_that_a_tool_gave_it() {
    let (pasted, pasted_picture) = kept(4);
    let (read, read_picture) = kept(5);
    let mut play = Play::of(record!("text"), &[]);
    play.take(&json!({
        "k": "row",
        "door": "prompt",
        "origin": {"kind": "composer"},
        "uuid": "p1",
        "content": [{"type": "text", "text": "What is this?"}, {"type": "image", "picture": pasted}],
    }));
    play.take(&json!({
        "k": "row",
        "door": "response",
        "origin": {"kind": "model"},
        "uuid": "p2",
        "content": [{
            "type": "tool_use",
            "id": "t1",
            "name": "Read",
            "input": {"file_path": "/home/sam/shop/shot.png"},
        }],
    }));
    play.take(&json!({
        "k": "row",
        "door": "tool-result",
        "uuid": "p3",
        "content": [{
            "type": "tool_result",
            "tool_use_id": "t1",
            "content": [{"type": "image", "picture": read}],
        }],
    }));

    let person = play
        .view
        .items
        .iter()
        .rev()
        .find_map(|item| match &item.body {
            ChatBody::Person { text, pictures, .. } => Some((text.clone(), pictures.clone())),
            _ => None,
        });
    assert_eq!(
        person,
        Some(("What is this?".to_owned(), vec![pasted_picture]))
    );
    assert_eq!(pictures_of_call(&play.view, "Read"), [read_picture]);
}

#[test]
fn a_claude_code_chat_that_links_again_shows_the_pictures_that_its_tools_gave_it() {
    let (read, read_picture) = kept(10);
    let mut play = Play::of(record!("text"), &[]);
    play.take(&json!({"k": "history", "rows": [{
        "role": "assistant",
        "text": "",
        "uuid": "h1",
        "toolUses": [{
            "tool": "Read",
            "input": {"file_path": "/home/sam/shop/shot.png"},
            "text": "",
            "pictures": [{"type": "image", "picture": read}],
        }],
    }]}));

    assert_eq!(pictures_of_call(&play.view, "Read"), [read_picture]);
}

#[test]
fn codex_shows_a_picture_that_it_viewed_in_its_step_and_one_that_it_drew_on_its_own() {
    let (viewed, viewed_picture) = kept(6);
    let (drawn, drawn_picture) = kept(7);
    let (addressed, addressed_picture) = kept(8);
    let (returned, returned_picture) = kept(9);
    let mut play = Play::codex(&[codex!("first")], &[]);
    let done = |item: Value| {
        json!({
            "k": "note",
            "m": "item/completed",
            "p": {"item": item, "threadId": "00000001-0000-7000-8000-000000000000", "turnId": "t"},
        })
    };
    play.take(&done(json!({
        "type": "imageView",
        "id": "v1",
        "path": "/home/sam/shop/shot.png",
        "picture": viewed,
    })));
    play.take(&done(json!({
        "type": "imageGeneration",
        "id": "g1",
        "status": "completed",
        "revisedPrompt": "a red fox in the snow",
        "picture": drawn,
    })));
    play.take(&done(json!({
        "type": "mcpToolCall",
        "id": "m1",
        "server": "browser",
        "tool": "screenshot",
        "status": "completed",
        "result": {"content": [
            {"type": "image", "annotations": {"audience": ["user"]}, "picture": addressed},
            {"type": "image", "picture": returned},
        ]},
    })));

    assert_eq!(pictures_of_call(&play.view, "imageView"), [viewed_picture]);
    assert_eq!(
        pictures_of_call(&play.view, "mcpToolCall"),
        [returned_picture]
    );
    assert_eq!(
        shown_pictures(&play.view),
        [
            (vec![drawn_picture], "a red fox in the snow".to_owned()),
            (vec![addressed_picture], String::new()),
        ]
    );
}

#[test]
fn codex_items_keep_their_pictures_on_the_computer_and_leave_the_files_of_codex_as_they_are() {
    use base64::Engine as _;
    let folder = tempfile::tempdir().expect("a folder");
    let folder = kodosi_os::fs::canonicalize(folder.path()).expect("its path");
    let (shot, store) = (folder.join("shot.png"), folder.join("kept"));
    std::fs::write(&shot, PICTURE).expect("Codex's file");
    let modified = std::fs::metadata(&shot)
        .and_then(|file| file.modified())
        .ok();
    let data = base64::engine::general_purpose::STANDARD.encode(PICTURE);
    let mut event = json!({"k": "note", "m": "item/completed", "p": {"item": {
        "type": "userMessage",
        "content": [
            {"type": "localImage", "path": shot},
            {"type": "image", "url": format!("data:image/png;base64,{data}")},
            {"type": "image", "url": "https://example.com/elsewhere.png"},
            {"type": "imageGeneration", "result": data},
        ],
    }}});
    assert!(codex::has_pictures(&event));

    codex::take_pictures(&mut event, &store);

    let content = &event["p"]["item"]["content"];
    let local = pictures::of(&content[0]).expect("the picture of the file");
    assert_eq!((local.width, local.height), (1, 1));
    assert!(store.join(&local.name).is_file());
    assert_eq!(
        pictures::of(&content[1]),
        Some(local.clone()),
        "the same bytes"
    );
    assert_eq!(
        pictures::of(&content[2]),
        None,
        "nothing comes from elsewhere"
    );
    assert_eq!(pictures::of(&content[3]), Some(local));
    assert!(
        content[3].get("result").is_none(),
        "the bytes stay out of the chat"
    );
    assert_eq!(
        std::fs::metadata(&shot)
            .and_then(|file| file.modified())
            .ok(),
        modified,
        "Codex's file stays as it was"
    );
}

#[test]
fn antigravity_shows_the_pictures_of_a_call_and_those_that_it_addresses_to_the_person_once() {
    let (looked, looked_picture) = kept(10);
    let (addressed, addressed_picture) = kept(11);
    let (drawn, drawn_picture) = kept(12);
    let mut play = Play::antigravity(
        antigravity!("allow"),
        &[ChatAnswer::Allow, ChatAnswer::Allow],
    );
    let update = |update: Value| {
        json!({
            "k": "note",
            "m": "session/update",
            "p": {"sessionId": "ab05ead0-ed08-43b7-b547-d2d6bc449422", "update": update},
        })
    };
    let call = update(json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "shot",
        "title": "Screenshot",
        "kind": "fetch",
        "status": "completed",
        "content": [
            {"type": "content", "content": {"type": "image", "picture": looked}},
            {"type": "content", "content": {
                "type": "image",
                "annotations": {"audience": ["user"]},
                "picture": addressed,
            }},
        ],
    }));
    play.take(&call);
    play.take(&call);
    play.take(&update(json!({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "image", "picture": drawn},
    })));

    let looked_at = play.view.items.iter().find_map(|item| match &item.body {
        ChatBody::Tool { tool } if tool.target == "Screenshot" => Some(tool.pictures.clone()),
        _ => None,
    });
    assert_eq!(looked_at, Some(vec![looked_picture]));
    assert_eq!(
        shown_pictures(&play.view),
        [
            (vec![addressed_picture], String::new()),
            (vec![drawn_picture], String::new()),
        ],
        "a call that tells its content again shows its picture once"
    );
}

#[tokio::test]
async fn a_viewer_gets_a_picture_of_the_chat_part_by_part_and_a_small_copy_of_a_large_one() {
    use base64::Engine as _;
    let folder = tempfile::tempdir().expect("a folder");
    let pictures = kodosi_os::fs::canonicalize(folder.path())
        .expect("the folder")
        .join("a");
    let mut seed = 7u32;
    let noise = image::RgbaImage::from_fn(1200, 600, |_, _| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let [red, green, blue, _] = seed.to_be_bytes();
        image::Rgba([red, green, blue, 255])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    noise
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("a PNG");
    let picture = crate::terminal::Picture::reported(bytes.into_inner().into()).expect("a picture");
    crate::terminal::save_picture(&pictures, &picture).expect("kept");
    let chat = ChatHandle::spawn("a".to_owned(), None, None, Some(pictures));
    let mut viewer = chat
        .attach("sam".to_owned(), "Sam".to_owned())
        .await
        .expect("the chat opens");
    frame(&mut viewer).await;
    let mut part = async |name: &str, small: bool, offset: u64| {
        let request = ChatRequest::Picture {
            name: name.to_owned(),
            small,
            offset,
        };
        send(&viewer, &request).await;
        let ChatFrame::Picture {
            offset: from,
            total,
            data,
            ..
        } = frame(&mut viewer).await
        else {
            panic!("a part of the picture");
        };
        assert_eq!(from, offset);
        (
            total,
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .expect("bytes"),
        )
    };

    let mut whole = Vec::new();
    loop {
        let (total, bytes) = part(&picture.name(), false, whole.len() as u64).await;
        assert!(bytes.len() <= crate::canvas::PART_BYTES);
        whole.extend(bytes);
        if whole.len() as u64 >= total {
            break;
        }
    }
    assert_eq!(whole, picture.bytes);
    assert!(whole.len() > crate::canvas::PART_BYTES, "it came in parts");

    let (total, small) = part(&picture.name(), true, 0).await;
    assert_eq!(total, small.len() as u64);
    let small = image::load_from_memory(&small).expect("a small copy");
    assert_eq!(
        (small.width(), small.height()),
        (SMALL_PICTURE_SIDE, SMALL_PICTURE_SIDE / 2)
    );

    let (total, nothing) = part("picture-0000000000000000.png", false, 0).await;
    assert_eq!(
        (total, nothing.len()),
        (0, 0),
        "a picture that the chat does not keep"
    );
}

async fn report(chat: &ChatHandle, link: &str, batch: u64, events: Vec<Value>) -> bool {
    let (reply, heard) = tokio::sync::oneshot::channel();
    let job = Job::Events {
        link: link.to_owned(),
        batch,
        events,
        process_session: None,
        reply,
    };
    chat.jobs()
        .upgrade()
        .expect("the chat")
        .send(job)
        .await
        .ok();
    heard.await.expect("the chat answers")
}

async fn frame(ends: &mut crate::canvas::PipeEnds) -> ChatFrame {
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), ends.receiver.recv())
        .await
        .expect("a frame in time")
        .expect("the pipe is open");
    serde_json::from_slice(&frame).expect("a frame of the chat")
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_session_s_own_program_names_the_conversation_that_its_app_shows() {
    let chat = ChatHandle::spawn(String::new(), None, None, None);
    let jobs = chat.jobs().upgrade().expect("the chat");
    let shown = |process_session| Job::AppShows {
        conversation: Some("c0ffee00-1111-4222-8333-444455556666".to_owned()),
        process_session: Some(process_session),
    };
    jobs.send(Job::Terminal {
        process_session: 40,
    })
    .await
    .ok();
    jobs.send(shown(41)).await.ok();
    assert_eq!(
        chat.app_conversation().await,
        None,
        "a program that left the session's terminal names none"
    );
    jobs.send(shown(40)).await.ok();
    assert_eq!(
        chat.app_conversation().await.as_deref(),
        Some("c0ffee00-1111-4222-8333-444455556666")
    );
    assert_eq!(
        chat.conversation().await,
        None,
        "another agent's restore never takes the app's conversation"
    );
}

#[tokio::test]
async fn an_answer_of_a_viewer_reaches_the_agent_before_or_after_the_agent_asks_for_it() {
    let (asking, _) = record!("command-allow")
        .split_once("{\"answer\"")
        .expect("the record has a question");
    for waits_first in [true, false] {
        let chat = ChatHandle::spawn(String::new(), None, None, None);
        assert!(report(&chat, "one", 1, events(record!("text"))).await);
        assert!(report(&chat, "one", 2, events(asking)).await);
        let mut viewer = chat
            .attach("7".to_owned(), "Sam".to_owned())
            .await
            .expect("the chat opens");
        let ChatFrame::Snapshot(snapshot) = frame(&mut viewer).await else {
            panic!("the chat as it is comes first");
        };
        let ask = snapshot.asks[0].id.clone();
        let jobs = chat.jobs().upgrade().expect("the chat");
        let wait = |ask: String| {
            let (reply, asked) = tokio::sync::oneshot::channel();
            let job = Job::Ask {
                link: "one".to_owned(),
                ask,
                reply,
            };
            jobs.try_send(job).ok();
            asked
        };
        let answer = serde_json::to_vec(&ChatRequest::Answer {
            ask: ask.clone(),
            answer: ChatAnswer::Allow,
        })
        .expect("a request");

        let asked = if waits_first {
            let asked = wait(ask.clone());
            viewer.sender.send(answer).await.expect("the pipe is open");
            asked
        } else {
            viewer.sender.send(answer).await.expect("the pipe is open");
            let ChatFrame::Update(update) = frame(&mut viewer).await else {
                panic!("a change");
            };
            assert!(
                update
                    .changes
                    .contains(&ChatChange::Asks { asks: Vec::new() })
            );
            wait(ask.clone())
        };

        let Ok(Asked::Decision(decision)) = asked.await else {
            panic!("the agent gets the decision");
        };
        assert_eq!(decision, json!({"behavior": "allow"}));
        assert!(matches!(wait(ask).await, Ok(Asked::Closed)));
    }
}

fn sam() -> ChatPerson {
    ChatPerson {
        id: "sam".to_owned(),
        name: "Sam".to_owned(),
    }
}

fn calls<'a>(play: &'a Play, method: &str) -> Vec<&'a Value> {
    play.calls
        .iter()
        .filter(|call| call["m"] == method)
        .collect()
}

#[test]
fn codex_shows_its_first_turn_from_the_moment_its_server_lets_the_chat_follow() {
    let play = Play::codex(&[codex!("first")], &[]);

    assert_eq!(play.people(), ["Say hello in five words."]);
    assert_eq!(play.answers(), ["Hello there, friend. Hope you're well."]);
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.view.state, ChatState::Idle);
    let facts = &play.view.facts;
    assert_eq!(facts.agent.as_deref(), Some("codex"));
    assert_eq!(facts.model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(facts.effort.as_deref(), Some("low"));
    assert_eq!(facts.mode, Some(ChatMode::Ask));
    assert_eq!(facts.folder.as_deref(), Some("/home/sam/shop"));
    assert_eq!(facts.context, Some(ChatContext::of(17172, 760_000)));
    assert_eq!(
        facts
            .limits
            .iter()
            .map(|limit| (limit.hours, limit.used))
            .collect::<Vec<_>>(),
        [(Some(720), 12)]
    );
    let followed = calls(&play, "thread/resume");
    assert_eq!(followed.len(), 2);
    assert!(
        followed
            .iter()
            .all(|call| call["p"]["threadId"] == "00000001-0000-7000-8000-000000000000")
    );
    assert_eq!(
        play.agent.conversation(),
        Some("00000001-0000-7000-8000-000000000000"),
        "the conversation that the terminal shows"
    );
}

#[test]
fn a_change_of_a_file_by_codex_shows_its_lines_and_is_allowed_once_or_for_the_session() {
    let play = Play::codex(&[codex!("first"), codex!("edit")], &[ChatAnswer::Allow]);

    let tools = play.tools();
    let tool = tools.last().expect("the change");
    assert_eq!((tool.kind, tool.state), (ToolKind::Edit, ToolState::Done));
    assert_eq!(tool.target, "notes.md");
    assert_eq!(
        tool.detail,
        Some(ToolDetail::Change {
            path: "/home/sam/shop/notes.md".to_owned(),
            added: 1,
            removed: 1,
            lines: vec![
                line(ChangeSign::Same, "- The tax is 24 percent."),
                line(ChangeSign::Removed, "- The totl must show two decimals."),
                line(ChangeSign::Added, "- The total must show two decimals."),
            ],
        })
    );

    Play::codex(&[codex!("first"), codex!("session")], &[ChatAnswer::Always]);
}

fn stopped_turn() -> (String, String) {
    let record = codex!("stop");
    let runs = record
        .lines()
        .position(|line| line.contains("item/commandExecution/outputDelta"))
        .expect("the command prints");
    (
        record.lines().take(runs + 1).collect::<Vec<_>>().join("\n"),
        record.lines().skip(runs + 1).collect::<Vec<_>>().join("\n"),
    )
}

#[test]
fn a_stop_of_the_chat_ends_the_turn_of_codex_and_the_command_that_codex_lets_run() {
    let (before, after) = stopped_turn();
    let mut play = Play::codex(&[codex!("first"), &before], &[]);
    assert_eq!(play.view.state, ChatState::Working);

    let Stop::Command(stop) = play.agent.stop(&play.chat) else {
        panic!("a turn runs");
    };
    assert_eq!(stop["m"], "turn/interrupt");
    assert_eq!(stop["p"]["turnId"], "turn10");

    play.more(&after, &[]);

    let ended = calls(&play, "thread/backgroundTerminals/terminate");
    assert_eq!(ended.len(), 1, "{:?}", play.calls);
    assert_eq!(ended[0]["p"]["processId"], "process6");
    let tools = play.tools();
    let tool = tools.last().expect("the command");
    assert_eq!(tool.state, ToolState::Stopped);
    assert_eq!(
        tool.detail,
        Some(ToolDetail::Command {
            command:
                "python3 -u -c \"import time; [print(i) or time.sleep(1) for i in range(25)]\""
                    .to_owned(),
            output: "0\n1\n2\n3\n".to_owned(),
            background: false,
        })
    );
    assert_eq!(play.ends().last(), Some(&TurnEnd::Stopped));
}

#[test]
fn a_message_goes_into_the_turn_of_codex_and_starts_the_next_turn_when_the_turn_ended_first() {
    let (before, after) = stopped_turn();
    let ended = after
        .lines()
        .position(|line| line.contains("turn/completed"))
        .expect("the end of the turn");
    let until = after.lines().take(ended + 1).collect::<Vec<_>>().join("\n");
    let mut play = Play::codex(&[codex!("first"), &before], &[]);
    play.chat.queue(
        "Print only the even numbers.".to_owned(),
        Some(sam()),
        Vec::new(),
    );

    let steer = play.agent.commands(&mut play.chat);
    assert_eq!(steer.len(), 1, "{steer:?}");
    assert_eq!(steer[0]["m"], "turn/steer");
    assert_eq!(
        steer[0]["p"]["threadId"],
        "00000001-0000-7000-8000-000000000000"
    );
    assert_eq!(steer[0]["p"]["expectedTurnId"], "turn10");
    assert_eq!(
        steer[0]["p"]["input"][0]["text"],
        "Print only the even numbers."
    );

    play.more(&until, &[]);
    assert_eq!(
        play.chat.queued().len(),
        1,
        "the message waits for Codex's answer"
    );
    play.take(&json!({
        "k": "reply",
        "tag": steer[0]["tag"],
        "e": {"code": -32600, "message": "no active turn to steer"},
    }));

    let start = play.agent.commands(&mut play.chat);
    assert_eq!(start.len(), 1, "{start:?}");
    assert_eq!(start[0]["m"], "turn/start");
    assert_eq!(
        start[0]["p"]["input"][0]["text"],
        "Print only the even numbers."
    );
}

#[cfg(unix)]
#[tokio::test]
async fn the_next_host_ends_a_server_of_codex_that_the_host_before_left() {
    use std::{os::unix::net::UnixListener, time::Duration};

    const NAME: &str =
        "chat::tests::the_next_host_ends_a_server_of_codex_that_the_host_before_left";
    const LEFT: &str = "KODOSI_TEST_LEFT_SERVER";
    if let Some(address) = std::env::var_os(LEFT) {
        let _server = UnixListener::bind(address).expect("the address is free");
        std::thread::sleep(Duration::from_secs(60));
        return;
    }
    let folder = tempfile::tempdir_in("/tmp").expect("a folder");
    let server = folder.path().join("codex-0123456789abcdef-s.sock");
    let closed = folder.path().join("codex-0123456789abcdef.sock");
    let other = folder.path().join("agents.sock");
    drop(UnixListener::bind(&closed).expect("the address is free"));
    std::fs::write(&other, "").expect("a file");
    let mut left = tokio::process::Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", NAME, "--test-threads=1"])
        .env(LEFT, &server)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .expect("the server starts");
    tokio::time::timeout(Duration::from_secs(30), async {
        while tokio::net::UnixStream::connect(&server).await.is_err() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the server takes programs");

    codex_link::end_left_servers(folder.path()).await;

    tokio::time::timeout(Duration::from_secs(10), left.wait())
        .await
        .expect("the server ended")
        .expect("the server was a child");
    assert!(!server.exists(), "the address of the server is free again");
    assert!(
        !closed.exists(),
        "the address that the earlier host served is gone"
    );
    assert!(other.exists(), "the other addresses of the folder stay");
}

async fn greet<S>(mut stream: S, session: uuid::Uuid) -> String
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let body = json!({
        "v": claude::VERSION,
        "terminal": session.to_string(),
        "link": "greeting",
        "batch": 1,
        "events": [{
            "k": "hello",
            "t": 1,
            "agent": "claude",
            "session": "11111111-1111-4111-8111-111111111111",
        }],
    })
    .to_string();
    let request = format!(
        "POST /v1/events HTTP/1.1\r\nhost: kodosi\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .expect("the host reads");
    let mut answer = vec![0; 256];
    let read = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut answer))
        .await
        .expect("the host answers in time")
        .expect("the host answers");
    String::from_utf8_lossy(&answer[..read])
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

async fn linked(chat: &SessionChat) {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        chat.handle.linked().wait_for(Option::is_some),
    )
    .await
    .expect("the chat follows the agent in time")
    .expect("the chat is there");
}

fn address<'a>(chat: &'a SessionChat, variable: &str) -> Option<&'a str> {
    chat.variables
        .iter()
        .find(|(name, _)| *name == variable)
        .map(|(_, address)| address.as_str())
}

#[tokio::test]
async fn an_agent_reaches_the_chat_of_its_session_at_the_addresses_that_the_session_names() {
    let root = tempfile::tempdir().expect("a data root");
    let links = Links::serve(root.path()).await;

    let session = uuid::Uuid::now_v7();
    let chat = links.room(session, root.path().join("files"));
    let file = address(&chat, LINK_VARIABLE).expect("the session names its socket file");
    let stream = kodosi_os::ipc::connect_file(std::path::Path::new(file))
        .await
        .expect("the host serves the socket file");
    assert_eq!(greet(stream, session).await, "HTTP/1.1 204 No Content");
    linked(&chat).await;

    let session = uuid::Uuid::now_v7();
    let chat = links.room(session, root.path().join("files"));
    let pipe = address(&chat, PIPE_VARIABLE);
    assert_eq!(pipe.is_some(), cfg!(windows));
    #[cfg(windows)]
    {
        let stream = tokio::net::windows::named_pipe::ClientOptions::new()
            .open(pipe.expect("the session names its pipe"))
            .expect("the host serves the pipe");
        assert_eq!(greet(stream, session).await, "HTTP/1.1 204 No Content");
        linked(&chat).await;
    }
}

#[test]
fn always_allows_the_commands_of_copilot_for_the_session_and_the_next_one_asks_nothing() {
    let play = Play::copilot(copilot!("always"), &[ChatAnswer::Always]);

    let asked = play
        .changes
        .iter()
        .filter(|change| matches!(change, ChatChange::Asks { asks } if !asks.is_empty()))
        .count();
    assert_eq!(asked, 1, "only the first call asked");
    assert_eq!(
        play.tools()
            .iter()
            .map(|tool| tool.state)
            .collect::<Vec<_>>(),
        [ToolState::Done, ToolState::Done]
    );
}

#[test]
fn a_stop_takes_back_the_message_that_copilot_has_not_read_and_sends_it_after_the_turn() {
    let (running, _) = split_at(copilot!("always"), "\"session.idle\"");
    let mut play = Play::copilot(&running, &[ChatAnswer::Always]);
    play.chat
        .queue("Also count the pens.".to_owned(), Some(sam()), Vec::new());
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 1, "text": "Also count the pens.", "steer": true})]
    );
    play.take(&json!({"k": "did", "n": 1}));
    assert_eq!(
        play.view.queued[0].given,
        Some(ChatGiven::Step),
        "Copilot has the message"
    );

    play.stop();
    assert_eq!(play.calls.last(), Some(&json!({"do": "stop", "back": [1]})));
    play.take(&json!({"k": "did", "n": 1, "back": true}));
    assert_eq!(
        play.view.queued[0].given, None,
        "Copilot gave the message back"
    );
    assert!(
        play.agent.commands(&mut play.chat).is_empty(),
        "the message waits for the end of the stopped turn"
    );

    for kind in ["abort", "session.idle"] {
        play.take(&json!({"k": "event", "type": kind, "data": {}, "at": 1_795_270_669_615_u64}));
    }
    assert_eq!(play.ends().last(), Some(&TurnEnd::Stopped));
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 2, "text": "Also count the pens."})]
    );
}

#[test]
fn a_stop_takes_back_pictures_without_words_that_copilot_has_not_read_and_they_show_who_sent_them()
{
    let file = "/run/kodosi/pictures/t/picture-0a1b2c3d4e5f6a7b.png";
    let (running, _) = split_at(copilot!("always"), "\"session.idle\"");
    let mut play = Play::copilot(&running, &[ChatAnswer::Always]);
    play.chat
        .queue(String::new(), Some(sam()), vec![file.to_owned()]);
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 1, "text": "", "pictures": [file], "steer": true})]
    );
    play.take(&json!({"k": "did", "n": 1}));
    assert_eq!(
        play.view.queued[0].given,
        Some(ChatGiven::Step),
        "Copilot has the pictures"
    );

    play.stop();
    assert_eq!(play.calls.last(), Some(&json!({"do": "stop", "back": [1]})));
    play.take(&json!({"k": "did", "n": 1, "back": true}));
    for kind in ["abort", "session.idle"] {
        play.take(&json!({"k": "event", "type": kind, "data": {}, "at": 1_795_270_669_615_u64}));
    }
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 2, "text": "", "pictures": [file]})]
    );

    play.take(&json!({"k": "did", "n": 2}));
    play.take(&json!({
        "k": "event",
        "type": "user.message",
        "data": {"content": "", "attachments": [{"type": "file", "path": file}]},
    }));
    assert_eq!(play.view.queued, [] as [ChatQueued; 0]);
    let by = play
        .view
        .items
        .iter()
        .rev()
        .find_map(|item| match &item.body {
            ChatBody::Person { by, .. } => Some(by.clone()),
            _ => None,
        });
    assert_eq!(by, Some(Some(sam())));
}

#[test]
fn copilot_s_link_changes_only_allowed_commands() {
    let mut play = Play::new(Box::new(Copilot::default()));
    assert_eq!(
        play.agent.change("/model gpt-6 --effort=high"),
        None,
        "a Copilot without its link takes no change from the chat"
    );
    play.take(&json!({"k": "hello", "agent": "copilot"}));
    for typed in ["/model gpt-6", "/permissions allow-all"] {
        assert_eq!(
            play.agent.change(typed),
            None,
            "a command of Copilot's terminal stays one, with its own questions there"
        );
    }
    let window = play.agent.change("/model --context=long_context").unwrap();
    assert_eq!(
        (&window["do"], &window["text"]),
        (&json!("change"), &json!("/model --context=long_context"))
    );
    assert!(play.agent.change("/rename Login fix").is_some());
}

fn split_at(record: &str, mark: &str) -> (String, String) {
    let at = record
        .lines()
        .position(|line| line.contains(mark))
        .expect("the mark");
    let lines = record.lines().collect::<Vec<_>>();
    (lines[..at].join("\n"), lines[at..].join("\n"))
}

#[test]
fn a_person_allows_a_command_and_a_file_of_antigravity_in_the_chat() {
    let (before, after) = split_at(antigravity!("allow"), "\"answer\"");
    let mut play = Play::antigravity(&before, &[]);

    assert_eq!(play.view.state, ChatState::Asking);
    let [ask] = play.view.asks.as_slice() else {
        panic!("one question");
    };
    let AskBody::Permission { tool, always, .. } = &ask.body else {
        panic!("a permission");
    };
    assert_eq!(
        (tool.name.as_str(), tool.target.as_str(), tool.state),
        ("run_command", "ls", ToolState::Asking)
    );
    assert_eq!(*always, None, "the agent offers to allow only this call");

    play.more(&after, &[ChatAnswer::Allow, ChatAnswer::Allow]);

    let [command, write] = play.tools()[..] else {
        panic!("two calls");
    };
    assert_eq!(command.state, ToolState::Done);
    assert!(
        matches!(&command.detail, Some(ToolDetail::Command { output, .. }) if output == "a.txt"),
        "the output without the agent's times and exit code: {:?}",
        command.detail
    );
    assert_eq!(
        (write.kind, write.target.as_str(), write.state),
        (ToolKind::Write, "notes.txt", ToolState::Done)
    );
    assert!(matches!(
        &write.detail,
        Some(ToolDetail::Change { path, added: 1, removed: 0, .. }) if path == "/home/ana/work/notes.txt"
    ));
    assert_eq!(play.answers(), ["I listed the files and wrote notes.txt."]);
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.view.state, ChatState::Idle);
    let facts = &play.view.facts;
    assert_eq!(
        (facts.model.as_deref(), facts.effort.as_deref(), facts.mode),
        (Some("gemini-3.1-pro"), Some("low"), Some(ChatMode::Ask))
    );
}

#[test]
fn antigravity_asks_in_a_form_and_takes_the_answer_in_the_same_turn() {
    let (before, after) = split_at(antigravity!("form"), "\"answer\"");
    let mut play = Play::antigravity(&before, &[]);

    assert_eq!(play.view.state, ChatState::Asking);
    let [ask] = play.view.asks.as_slice() else {
        panic!("one question");
    };
    let AskBody::Question { questions } = &ask.body else {
        panic!("a question");
    };
    let [question] = questions.as_slice() else {
        panic!("one question in the form");
    };
    assert_eq!(question.question, "Which color do you prefer?");
    assert_eq!(
        question
            .options
            .iter()
            .map(|option| option.label.as_str())
            .collect::<Vec<_>>(),
        ["red", "green", "blue"]
    );

    play.more(
        &after,
        &[ChatAnswer::Answers {
            answers: vec![vec!["green".to_owned()]],
        }],
    );

    let [asked, helper] = play.tools()[..] else {
        panic!("the question and the subagent");
    };
    assert_eq!(
        (asked.kind, asked.target.as_str(), asked.state),
        (
            ToolKind::Question,
            "Which color do you prefer?",
            ToolState::Done
        )
    );
    assert!(
        matches!(&asked.detail, Some(ToolDetail::Question { answers, .. }) if answers == &["green"])
    );
    assert_eq!(
        (helper.kind, helper.target.as_str()),
        (ToolKind::Agent, "Directory Lister")
    );
    assert_eq!(
        play.people(),
        [
            "Use your question tool to ask me which color I prefer.",
            "Start a subagent to list the files."
        ],
        "the answer goes in the form, not as a message"
    );
    assert_eq!(play.ends(), [TurnEnd::Done, TurnEnd::Done]);
    assert!(
        play.view
            .commands
            .iter()
            .any(|command| command.name == "goal")
    );
}

#[test]
fn a_restored_antigravity_loads_its_conversation_with_its_history() {
    let play = Play::antigravity(antigravity!("load"), &[]);

    let load = calls(&play, "session/load");
    assert_eq!(load.len(), 1);
    let session = load[0]["p"]["sessionId"]
        .as_str()
        .expect("the conversation");
    assert_eq!(play.agent.conversation(), Some(session));
    assert_eq!(
        play.people(),
        ["Change a.txt to two, then read missing.txt."]
    );
    assert_eq!(
        play.tools()
            .iter()
            .map(|tool| (tool.name.as_str(), tool.state))
            .collect::<Vec<_>>(),
        [
            ("read_file", ToolState::Done),
            ("edit_file", ToolState::Done),
            ("run_command", ToolState::Failed)
        ]
    );
    assert_eq!(play.answers(), ["a.txt now says two."]);
}

fn timber_elk() -> Peer {
    Peer {
        shown: ChatPeer {
            terminal: "b".to_owned(),
            name: "Timber Elk".to_owned(),
            agent: "copilot".to_owned(),
            place: "site".to_owned(),
        },
        name: "Timber Elk".to_owned(),
        agent: crate::agents::Agent::Copilot,
    }
}

async fn chat_that_reaches_timber_elk() -> (
    ChatHandle,
    tokio::sync::watch::Sender<mention::Peers>,
    crate::canvas::PipeEnds,
) {
    let itself = Peer {
        shown: ChatPeer {
            terminal: "a".to_owned(),
            name: "Sandy Condor".to_owned(),
            ..timber_elk().shown
        },
        ..timber_elk()
    };
    let (peers, known) =
        tokio::sync::watch::channel(std::sync::Arc::new(vec![timber_elk(), itself]));
    let chat = ChatHandle::spawn("a".to_owned(), Some(known), None, None);
    assert!(report(&chat, "one", 1, events(record!("text"))).await);
    let mut viewer = chat
        .attach("sam".to_owned(), "Sam".to_owned())
        .await
        .expect("the chat opens");
    let ChatFrame::Snapshot(snapshot) = frame(&mut viewer).await else {
        panic!("the chat as it is comes first");
    };
    assert_eq!(
        snapshot.peers,
        [timber_elk().shown],
        "the chat lists the agents of the other terminals, not its own"
    );
    (chat, peers, viewer)
}

const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0bIDATx\x9cc`\0\x02\0\0\x05\0\x01z^\xab?\0\0\0\0IEND\xaeB`\x82";

async fn send(viewer: &crate::canvas::PipeEnds, request: &ChatRequest) {
    let request = serde_json::to_vec(request).expect("a request");
    viewer.sender.send(request).await.expect("the pipe is open");
}

async fn prompted(chat: &ChatHandle) -> String {
    let (reply, commands) = tokio::sync::oneshot::channel();
    let next = Job::Next {
        link: "one".to_owned(),
        reply,
    };
    chat.jobs()
        .upgrade()
        .expect("the chat")
        .send(next)
        .await
        .ok();
    let commands = commands.await.expect("the chat answers").expect("commands");
    let [command] = commands.as_slice() else {
        panic!("one command: {commands:?}");
    };
    assert_eq!(command["do"], "prompt");
    command["text"].as_str().expect("the text").to_owned()
}

async fn recorded(chat: &ChatHandle, viewer: &mut crate::canvas::PipeEnds, text: &str) -> ChatBody {
    let row = json!({
        "k": "row",
        "t": 1_795_226_800_000_u64,
        "door": "prompt",
        "origin": {"kind": "plugin", "name": "kodosi", "asUser": true},
        "uuid": "5f1e2d3c-4b5a-4968-8776-655443322110",
        "content": [{"type": "text", "text": text}],
    });
    assert!(report(chat, "one", 2, vec![row]).await);
    loop {
        if let ChatFrame::Update(update) = frame(viewer).await {
            for change in update.changes {
                if let ChatChange::Item { item } = change
                    && matches!(item.body, ChatBody::Person { .. })
                {
                    return item.body;
                }
            }
        }
    }
}

#[tokio::test]
async fn an_agent_learns_who_a_message_names_and_the_chat_shows_the_words_alone() {
    let (chat, _peers, mut viewer) = chat_that_reaches_timber_elk().await;
    let words = "Ask @timber elk for the schema.";
    send(
        &viewer,
        &ChatRequest::Send {
            id: "m".to_owned(),
            text: words.to_owned(),
            pictures: Vec::new(),
            files: Vec::new(),
        },
    )
    .await;

    let said = prompted(&chat).await;
    assert_eq!(
        said,
        format!(
            "{words}\n\n[Kodosi] @Timber Elk is Copilot CLI in a Kodosi session. Details: kodosi session info \"Timber Elk\""
        )
    );
    assert_eq!(
        recorded(&chat, &mut viewer, &said).await,
        ChatBody::Person {
            text: words.to_owned(),
            by: Some(sam()),
            mentions: vec![ChatMention {
                name: "Timber Elk".to_owned(),
                agent: "copilot".to_owned(),
            }],
            handoff: None,
            pictures: Vec::new(),
            files: Vec::new(),
        }
    );
}

#[tokio::test]
async fn the_picture_and_the_file_of_a_message_reach_claude_code_as_files_and_show_with_the_words()
{
    use base64::Engine as _;
    let folder = tempfile::tempdir().expect("a folder");
    let root = kodosi_os::fs::canonicalize(folder.path()).expect("the folder");
    let (kept, shown) = (root.join("a"), root.join("shown"));
    let chat = ChatHandle::spawn(
        "a".to_owned(),
        None,
        Some(kept.clone()),
        Some(shown.clone()),
    );
    assert!(report(&chat, "one", 1, events(record!("text"))).await);
    let mut viewer = chat
        .attach("sam".to_owned(), "Sam".to_owned())
        .await
        .expect("the chat opens");
    frame(&mut viewer).await;
    let words = "What is on it?";
    send(
        &viewer,
        &ChatRequest::Send {
            id: "m".to_owned(),
            text: words.to_owned(),
            pictures: vec![base64::engine::general_purpose::STANDARD.encode(PICTURE)],
            files: vec![ChatSentFile {
                name: "notes.txt".to_owned(),
                data: base64::engine::general_purpose::STANDARD.encode(b"plan"),
            }],
        },
    )
    .await;
    assert_eq!(
        frame(&mut viewer).await,
        ChatFrame::Sent {
            id: "m".to_owned(),
            refusal: None
        },
        "the viewer hears first that the chat took its message"
    );

    let said = prompted(&chat).await;
    let notes = kept.join("notes.txt");
    assert_eq!(std::fs::read(&notes).expect("the file"), b"plan");
    let saved = std::fs::read_dir(&kept)
        .expect("the files of the session")
        .map(|entry| entry.expect("a file").path())
        .filter(|path| *path != notes)
        .collect::<Vec<_>>();
    let [picture] = saved.as_slice() else {
        panic!("one picture: {saved:?}");
    };
    assert_eq!(std::fs::read(picture).expect("the picture"), PICTURE);
    let name = picture
        .file_name()
        .and_then(|name| name.to_str())
        .expect("its name");
    let (picture, notes) = (picture.display(), notes.display());
    assert_eq!(
        said,
        format!(
            "{words}\n\n[Kodosi] The person sent a file: {notes}\n\n[Kodosi] The person sent a picture. Read this file to see it: {picture}"
        )
    );
    let ChatBody::Person {
        text,
        pictures,
        files,
        ..
    } = recorded(&chat, &mut viewer, &said).await
    else {
        panic!("the person's message");
    };
    assert_eq!(text, words);
    assert_eq!(
        pictures,
        [ChatPicture {
            width: 1,
            height: 1,
            ..mention::picture(&picture.to_string())
        }],
        "the chat knows the size of the picture that it kept"
    );
    assert_eq!(
        files,
        [ChatFile {
            name: "notes.txt".to_owned()
        }]
    );

    let asked = ChatRequest::Picture {
        name: name.to_owned(),
        small: false,
        offset: 0,
    };
    send(&viewer, &asked).await;
    let data = loop {
        if let ChatFrame::Picture { data, .. } = frame(&mut viewer).await {
            break data;
        }
    };
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .expect("bytes"),
        PICTURE,
        "the chat shows the picture from the session's files, of which it keeps no copy"
    );
    assert!(!shown.exists());
}

#[tokio::test]
async fn a_full_chat_tells_the_viewer_and_keeps_no_picture_of_the_message() {
    use base64::Engine as _;
    let folder = tempfile::tempdir().expect("a folder");
    let kept = kodosi_os::fs::canonicalize(folder.path())
        .expect("the folder")
        .join("a");
    let chat = ChatHandle::spawn("a".to_owned(), None, Some(kept.clone()), None);
    assert!(report(&chat, "one", 1, events(record!("text"))).await);
    let mut viewer = chat
        .attach("sam".to_owned(), "Sam".to_owned())
        .await
        .expect("the chat opens");
    frame(&mut viewer).await;
    for number in 1..MOST_QUEUED {
        let text = format!("Message {number}");
        send(
            &viewer,
            &ChatRequest::Send {
                id: number.to_string(),
                text,
                pictures: Vec::new(),
                files: Vec::new(),
            },
        )
        .await;
    }
    send(
        &viewer,
        &ChatRequest::Send {
            id: "command".to_owned(),
            text: "/compact".to_owned(),
            pictures: Vec::new(),
            files: Vec::new(),
        },
    )
    .await;
    send(
        &viewer,
        &ChatRequest::Send {
            id: "late".to_owned(),
            text: "What is on it?".to_owned(),
            pictures: vec![base64::engine::general_purpose::STANDARD.encode(PICTURE)],
            files: Vec::new(),
        },
    )
    .await;

    let refusal = loop {
        if let ChatFrame::Sent { id, refusal } = frame(&mut viewer).await
            && id == "late"
        {
            break refusal;
        }
    };
    assert_eq!(
        refusal.map(|refusal| refusal.to_string()).as_deref(),
        Some("The agent already has 16 messages waiting. Send this one once it has read one.")
    );
    assert!(!kept.exists());
}

fn message(id: &str, text: &str) -> ChatRequest {
    ChatRequest::Send {
        id: id.to_owned(),
        text: text.to_owned(),
        pictures: Vec::new(),
        files: Vec::new(),
    }
}

async fn answered_and_waiting(
    viewer: &mut crate::canvas::PipeEnds,
    answers: usize,
    waiting: usize,
) -> (Vec<(String, Option<crate::text::Text>)>, Vec<String>) {
    let (mut heard, mut queued) = (Vec::new(), Vec::new());
    while heard.len() < answers || queued.len() < waiting {
        match frame(viewer).await {
            ChatFrame::Sent { id, refusal } => heard.push((id, refusal)),
            ChatFrame::Update(update) => {
                for change in update.changes {
                    if let ChatChange::Queued { queued: now } = change {
                        queued = now.into_iter().map(|queued| queued.text).collect();
                    }
                }
            }
            ChatFrame::Snapshot(snapshot) => {
                queued = snapshot
                    .queued
                    .into_iter()
                    .map(|queued| queued.text)
                    .collect();
            }
            ChatFrame::Picture { .. } => {}
        }
    }
    (heard, queued)
}

async fn chat_with_a_queue() -> (ChatHandle, crate::canvas::PipeEnds) {
    let chat = ChatHandle::spawn("a".to_owned(), None, None, None);
    assert!(report(&chat, "one", 1, events(record!("text"))).await);
    let mut viewer = chat
        .attach("sam".to_owned(), "Sam".to_owned())
        .await
        .expect("the chat opens");
    frame(&mut viewer).await;
    (chat, viewer)
}

#[tokio::test]
async fn a_message_sent_again_through_a_new_pipe_reaches_the_agent_once() {
    let (chat, mut viewer) = chat_with_a_queue().await;
    send(&viewer, &message("m", "Fix the login test")).await;
    answered_and_waiting(&mut viewer, 1, 1).await;
    drop(viewer);
    let mut viewer = chat
        .attach("sam".to_owned(), "Sam".to_owned())
        .await
        .expect("the chat opens again");

    send(&viewer, &message("m", "Fix the login test")).await;
    send(&viewer, &message("n", "Then run it")).await;

    let (heard, queued) = answered_and_waiting(&mut viewer, 2, 2).await;
    assert_eq!(heard, [("m".to_owned(), None), ("n".to_owned(), None)]);
    assert_eq!(queued, ["Fix the login test", "Then run it"]);
}

#[tokio::test]
async fn a_message_with_too_long_an_id_is_refused() {
    let (_chat, mut viewer) = chat_with_a_queue().await;

    send(
        &viewer,
        &message(&"x".repeat(MOST_MESSAGE_ID + 1), "Keep this id"),
    )
    .await;
    send(&viewer, &message("m", "Fix the login test")).await;

    let (heard, queued) = answered_and_waiting(&mut viewer, 1, 1).await;
    assert_eq!(heard, [("m".to_owned(), None)]);
    assert_eq!(queued, ["Fix the login test"]);
}

#[tokio::test]
async fn a_hand_off_gives_the_agent_the_work_of_another_and_the_chat_shows_whose() {
    let (chat, _peers, mut viewer) = chat_that_reaches_timber_elk().await;
    send(
        &viewer,
        &ChatRequest::HandOff {
            terminal: "a".to_owned(),
        },
    )
    .await;
    send(
        &viewer,
        &ChatRequest::HandOff {
            terminal: "b".to_owned(),
        },
    )
    .await;

    let said = prompted(&chat).await;
    assert_eq!(
        said,
        "[Kodosi] Hand-off: continue the work of @Timber Elk, Copilot CLI in a Kodosi session. Read its conversation: kodosi session read \"Timber Elk\" --conversation",
        "the work of the agent itself is no hand-off"
    );
    assert_eq!(
        recorded(&chat, &mut viewer, &said).await,
        ChatBody::Person {
            text: String::new(),
            by: Some(sam()),
            mentions: Vec::new(),
            handoff: Some(ChatMention {
                name: "Timber Elk".to_owned(),
                agent: "copilot".to_owned(),
            }),
            pictures: Vec::new(),
            files: Vec::new(),
        }
    );
}

#[test]
fn another_agent_reads_where_the_pictures_and_files_of_a_message_are_on_this_computer() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("picture-0a1b2c3d4e5f6a7b.png");
    std::fs::write(&file, b"\x89PNG\r\n\x1a\nrest").expect("the picture");
    let notes = folder.path().join("notes.txt");
    std::fs::write(&notes, b"plan").expect("the file");
    let shown = tempfile::tempdir().expect("the folder of the chat's pictures");
    let drawn = shown.path().join("picture-1a1b2c3d4e5f6a7b.png");
    std::fs::write(&drawn, b"\x89PNG\r\n\x1a\nmore").expect("the agent's picture");
    let named = |name: &str| ChatPicture {
        name: name.to_owned(),
        ..ChatPicture::default()
    };
    let chat = ChatSnapshot {
        items: vec![
            ChatItem {
                id: "a".to_owned(),
                at: 1,
                body: ChatBody::Person {
                    text: "What is on it?".to_owned(),
                    by: None,
                    mentions: Vec::new(),
                    handoff: None,
                    pictures: vec![
                        named("picture-0a1b2c3d4e5f6a7b.png"),
                        ChatPicture::default(),
                    ],
                    files: vec![ChatFile {
                        name: "notes.txt".to_owned(),
                    }],
                },
            },
            ChatItem {
                id: "b".to_owned(),
                at: 2,
                body: ChatBody::Pictures {
                    pictures: vec![named("picture-1a1b2c3d4e5f6a7b.png")],
                    text: String::new(),
                },
            },
        ],
        ..ChatSnapshot::default()
    };

    assert_eq!(
        transcript(&chat, &[folder.path().to_owned(), shown.path().to_owned()]),
        Some(format!(
            "User: What is on it?\n  (sent a picture: {})\n  (sent a picture)\n  (sent a file: {})\n  (showed a picture: {})",
            file.display(),
            notes.display(),
            drawn.display()
        ))
    );
    assert_eq!(
        transcript(&chat, &[]).as_deref(),
        Some(
            "User: What is on it?\n  (sent a picture)\n  (sent a picture)\n  (sent a file: notes.txt)\n  (showed a picture)"
        ),
        "another computer keeps the files"
    );
}
