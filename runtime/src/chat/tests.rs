use serde_json::{Value, json};

use super::{
    agent::{Agent, Stop},
    antigravity::Antigravity,
    claude::Claude,
    codex::Codex,
    copilot::Copilot,
    room::{ChatHandle, Job},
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

fn events(record: &str) -> Vec<Value> {
    record
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line of the record"))
        .collect()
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

#[test]
fn an_antigravity_restore_never_substitutes_a_new_conversation() {
    let (replay, _) = split_at(antigravity!("load"), "\"tag\":\"session:load\"");
    let mut rejected = Play::antigravity(&replay, &[]);
    let history = rejected
        .people()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    rejected.more(
        r#"{"k":"reply","tag":"session:load","t":2,"e":{"message":"The requested conversation could not be loaded."}}"#,
        &[],
    );
    rejected.more(
        r#"{"k":"note","m":"session/update","p":{"sessionId":"unrelated","update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"late update"}}}}"#,
        &[],
    );

    let mut hello: Value = serde_json::from_str(replay.lines().next().unwrap()).unwrap();
    hello["started"]["agentCapabilities"]["loadSession"] = json!(false);
    let unsupported = Play::antigravity(&hello.to_string(), &[]);
    for play in [&rejected, &unsupported] {
        assert!(
            calls(play, "session/new").is_empty(),
            "a restore is not a new conversation"
        );
        assert!(play.view.items.iter().any(|item| matches!(
            &item.body, ChatBody::Note { note: ChatNote::Failed { error, .. } } if !error.is_empty()
        )), "the failure is visible");
        assert!(
            !play.agent.is_linked(),
            "no prompts go to an unloaded conversation"
        );
    }
    assert!(!history.is_empty());
    assert_eq!(
        rejected.people(),
        history,
        "keep history that the provider already replayed"
    );
}

const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0bIDATx\x9cc`\0\x02\0\0\x05\0\x01z^\xab?\0\0\0\0IEND\xaeB`\x82";

async fn send(viewer: &crate::canvas::PipeEnds, request: &ChatRequest) {
    let request = serde_json::to_vec(request).expect("a request");
    viewer.sender.send(request).await.expect("the pipe is open");
}

#[tokio::test]
async fn a_saved_prompt_only_reaches_the_chosen_agent_as_text() {
    use crate::agents::Agent;
    let chat = ChatHandle::spawn("recipient".into(), None, None, None);
    assert!(
        report(
            &chat,
            "chosen",
            1,
            vec![json!({"k":"hello","agent":"copilot"})]
        )
        .await
    );
    let mut viewer = chat.attach("me".into(), "Me".into()).await.unwrap();
    frame(&mut viewer).await;
    let text = "  /plan @another\n  keep this line\t ";
    for (id, agent, refused) in [
        ("stale", Agent::Claude, true),
        ("chosen", Agent::Copilot, false),
    ] {
        send(
            &viewer,
            &ChatRequest::Send {
                id: id.into(),
                text: text.into(),
                prompt_for: Some(agent),
                pictures: Vec::new(),
                files: Vec::new(),
            },
        )
        .await;
        loop {
            if let ChatFrame::Sent { id: sent, refusal } = frame(&mut viewer).await {
                assert_eq!(sent, id);
                assert_eq!(refusal.is_some(), refused);
                break;
            }
        }
    }
    let (reply, next) = tokio::sync::oneshot::channel();
    chat.jobs()
        .upgrade()
        .unwrap()
        .send(Job::Next {
            link: "chosen".into(),
            reply,
        })
        .await
        .ok();
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(5), next)
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
        [json!({"do":"prompt","n":1,"text":text})]
    );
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
                prompt_for: None,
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
            prompt_for: None,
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
            prompt_for: None,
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
        prompt_for: None,
        pictures: Vec::new(),
        files: Vec::new(),
    }
}

#[test]
fn claude_keeps_the_starting_prompt_identifiable_until_it_reads_or_returns_it() {
    let mut play = Play::default();
    play.take(&json!({"k": "hello", "agent": "claude"}));
    let first = play
        .chat
        .queue("first".to_owned(), Some(sam()), vec![])
        .unwrap();
    let second = play.chat.queue("second".to_owned(), None, vec![]).unwrap();
    let commands = play.agent.commands(&mut play.chat);
    assert_eq!(commands.len(), 2);
    assert!(play.chat.queued()[0].starting);
    assert!(!play.chat.queued()[1].starting);
    assert!(play.chat.items().is_empty());

    play.take(&json!({"k":"turn"}));
    assert!(play.chat.queued()[0].starting);
    play.take(
        &json!({"k":"row", "door":"prompt", "origin":{"kind":"plugin","asUser":true},
        "uuid":"one", "content":[{"type":"text","text":"rewritten first"}]}),
    );
    assert_eq!(play.chat.items()[0].id, first);
    assert!(matches!(&play.chat.items()[0].body,
        ChatBody::Person { text, by, .. } if text == "rewritten first" && *by == Some(sam())));
    assert_eq!(play.chat.queued()[0].id, second);
    assert!(!play.chat.queued()[0].starting);

    play.take(&json!({"k":"did", "n":commands[1]["n"], "drop":"the prompt was removed from the queue before it ran"}));
    assert_eq!(play.chat.queued()[0].given, None);
    assert_eq!(play.chat.items().len(), 1);
}

#[test]
fn retrying_a_returned_start_does_not_pass_a_prompt_that_claude_still_has() {
    let mut play = Play::default();
    play.take(&json!({"k":"hello","agent":"claude"}));
    for words in ["first", "second"] {
        play.chat.queue(words.to_owned(), None, vec![]);
    }
    let given = play.agent.commands(&mut play.chat);
    play.take(&json!({"k":"did", "n":given[0]["n"], "drop":"the prompt was removed from the queue before it ran"}));
    assert!(!play.chat.queued()[0].starting);
    assert_eq!(play.chat.queued()[0].given, None);

    play.agent.retry();
    let retried = play.agent.commands(&mut play.chat);
    assert_eq!(retried[0]["text"], "first");
    assert!(!play.chat.queued().iter().any(|entry| entry.starting));
    assert!(play.chat.items().is_empty());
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
async fn a_viewer_that_falls_behind_reopens_at_the_current_revision() {
    let (chat, slow) = chat_with_a_queue().await;
    let last = 2 + slow.receiver.max_capacity() as u64;
    for batch in 2..=last {
        assert!(
            report(
                &chat,
                "one",
                batch,
                vec![json!({"k":"cwd", "cwd":format!("/work/{batch}")})]
            )
            .await
        );
    }
    tokio::time::timeout(std::time::Duration::from_secs(2), slow.sender.closed())
        .await
        .expect("missing an update retires the whole pipe");
    let mut again = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let ChatFrame::Snapshot(snapshot) = frame(&mut again).await else {
        panic!("a new pipe starts with a snapshot");
    };
    assert_eq!(snapshot.facts.folder, Some(format!("/work/{last}")));
}

#[tokio::test]
async fn a_viewer_that_cannot_receive_an_acknowledgement_does_not_send_a_message() {
    let (chat, mut old) = chat_with_a_queue().await;
    old.receiver.close();
    send(&old, &message("unread", "Please wait")).await;
    tokio::time::timeout(std::time::Duration::from_secs(2), old.sender.closed())
        .await
        .expect("the old request pipe is retired too");
    let mut again = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let ChatFrame::Snapshot(snapshot) = frame(&mut again).await else {
        panic!("a new pipe starts with the current conversation");
    };
    assert!(
        snapshot
            .queued
            .iter()
            .all(|queued| queued.text != "Please wait")
    );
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

#[test]
fn antigravity_shows_sent_message_and_thinking_immediately_on_dispatch() {
    let mut play = Play::new(Box::new(Antigravity::default()));
    play.take(&json!({"k": "hello", "agent": "antigravity", "folder": "/tmp"}));
    drop(play.agent.commands(&mut play.chat));
    play.take(&json!({"k": "reply", "tag": "session:new", "r": {"sessionId": "s1"}}));
    drop(play.agent.commands(&mut play.chat));
    play.follow();

    let queued = play
        .chat
        .queue("idk".to_owned(), Some(sam()), vec![])
        .unwrap();
    let commands = play.agent.commands(&mut play.chat);
    play.follow();

    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0]["m"], "session/prompt");
    assert!(
        play.view.queued.is_empty(),
        "dispatched prompt must not linger in queued"
    );
    assert_eq!(play.view.state, ChatState::Working);
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    assert_eq!(play.view.items.len(), 1);
    assert_eq!(play.view.items[0].id, queued);
    assert!(matches!(&play.view.items[0].body, ChatBody::Person { text, .. } if text == "idk"));
}

#[test]
fn copilot_marks_initial_prompt_starting_and_keeps_its_id_when_echoed() {
    let mut play = Play::new(Box::new(Copilot::default()));
    play.more(copilot!("start"), &[]);
    let queued = play
        .chat
        .queue("hello".to_owned(), Some(sam()), vec![])
        .unwrap();
    let commands = play.agent.commands(&mut play.chat);
    play.follow();

    assert_eq!(commands.len(), 1);
    assert_eq!(play.view.queued.len(), 1);
    assert!(
        play.view.queued[0].starting,
        "idle prompt must render in thread without flashing queued"
    );

    play.take(&json!({"k": "event", "t": 1, "type": "user.message", "data": {"content": "hello"}}));
    play.follow();
    assert!(play.view.queued.is_empty());
    assert_eq!(
        play.view.items.last().map(|item| item.id.as_str()),
        Some(queued.as_str())
    );
}

#[test]
fn refused_starting_prompt_clears_given_so_it_remains_removable() {
    let mut play = Play::new(Box::new(Copilot::default()));
    play.more(copilot!("start"), &[]);
    let queued = play
        .chat
        .queue("hello".to_owned(), Some(sam()), vec![])
        .unwrap();
    let commands = play.agent.commands(&mut play.chat);
    play.follow();
    assert!(play.view.queued[0].starting);
    assert_eq!(play.view.queued[0].given, Some(ChatGiven::Turn));

    play.take(&json!({"k": "did", "n": commands[0]["n"], "error": "rate limited"}));
    play.follow();
    assert_eq!(play.view.queued.len(), 1);
    assert_eq!(play.view.queued[0].id, queued);
    assert!(!play.view.queued[0].starting);
    assert_eq!(play.view.queued[0].given, None);
    assert_eq!(play.view.queued[0].refused.as_deref(), Some("rate limited"));

    let mut lost_play = Play::new(Box::new(Copilot::default()));
    lost_play.more(copilot!("start"), &[]);
    let id = lost_play
        .chat
        .queue("reconnect me".to_owned(), Some(sam()), vec![])
        .unwrap();
    drop(lost_play.agent.commands(&mut lost_play.chat));
    lost_play.follow();
    assert!(lost_play.view.queued[0].starting);
    assert_eq!(lost_play.view.queued[0].given, Some(ChatGiven::Turn));
    drop(lost_play.agent.lost(&mut lost_play.chat));
    lost_play.follow();
    assert_eq!(lost_play.view.queued[0].id, id);
    assert!(!lost_play.view.queued[0].starting);
    assert_eq!(lost_play.view.queued[0].given, None);
}
