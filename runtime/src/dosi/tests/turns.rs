use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::agents::{Agent, AgentChoiceChange, AgentPick, Runner};
use crate::dosi::{
    DosiAgent, DosiBody, DosiComputer, DosiEntry, DosiItem, DosiLog, DosiMemoryLine, DosiRecord,
    DosiTone, DosiToolStatus, ListenSide, ListenWord, Message, Output, SharedInstructions, Viewer,
    apply_memory,
    engine::{Answer, Engine, Runners},
};

const STUB: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s\n' "$*" >> "$here/arguments"
printf '%s' "$KODOSI_DOSI_TOKEN" > "$here/token"
session=""
resumed=no
while [ $# -gt 0 ]; do
  case "$1" in
    --session-id) session="$2"; shift ;;
    --resume) session="$2"; resumed=yes; shift ;;
  esac
  shift
done
if [ "$resumed" = yes ] && [ -e "$here/missing" ]; then
  rm "$here/missing"
  echo "No conversation found with session ID: $session" >&2
  exit 1
fi
echo "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"$session\"}"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$here/input"
  case "$line" in
    *'"subtype":"interrupt"'*)
      echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"rejected","is_error":true}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"result":""}'
      ;;
    *'"content":"slow'*)
      echo '{"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"kodosi session read api"}}]}}'
      ;;
    *'"type":"user"'*)
      echo '{"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Two "}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"need you."}}}'
      echo '{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"Two need you."}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"result":"Two need you."}'
      ;;
  esac
done
"#;

struct Stub {
    program: PathBuf,
}

impl Runners for Stub {
    fn installed(&self) -> Answer<Option<Vec<DosiAgent>>> {
        Box::pin(async {
            Some(vec![
                DosiAgent {
                    agent: Agent::Claude,
                    installed: true,
                },
                DosiAgent {
                    agent: Agent::Codex,
                    installed: false,
                },
            ])
        })
    }

    fn runner(&self, _: Agent, _: Option<String>) -> Answer<Result<Runner, String>> {
        let program = self.program.clone();
        Box::pin(async move {
            Ok(Runner {
                program,
                path: std::env::var_os("PATH"),
                variables: Vec::new(),
            })
        })
    }
}

#[derive(Default)]
struct Server {
    records: Vec<(Uuid, DosiRecord)>,
    instructions: Option<SharedInstructions>,
    memory: Option<Vec<DosiMemoryLine>>,
    devices: BTreeSet<String>,
}

impl Server {
    fn device(server: &Arc<Mutex<Self>>) -> Uuid {
        let device = Uuid::now_v7();
        server.lock().unwrap().devices.insert(device.to_string());
        device
    }

    fn read(&self, device: Uuid, after: u64) -> DosiLog {
        if after > self.records.len() as u64 {
            return DosiLog {
                reset: true,
                ..DosiLog::default()
            };
        }
        let entries = (1..)
            .zip(&self.records)
            .filter(|(sequence, _)| *sequence > after)
            .map(|(sequence, (writer, record))| DosiEntry {
                sequence,
                mine: *writer == device,
                device: writer.to_string(),
                record: record.clone(),
            })
            .collect::<Vec<_>>();
        DosiLog {
            sequence: entries.last().map_or(after, |entry| entry.sequence),
            entries,
            instructions: self.instructions.clone(),
            memory: self.memory.clone(),
            reset: false,
            devices: self.devices.clone(),
        }
    }
}

struct Shared {
    server: Arc<Mutex<Server>>,
    user: Uuid,
    device: Uuid,
}

struct Rig {
    engine: Engine,
    messages: mpsc::Receiver<Message>,
    base: PathBuf,
    shared: Option<Shared>,
    _root: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = kodosi_os::fs::canonicalize(root.path()).unwrap();
        let (engine, messages) = Self::engine(&base);
        Self {
            engine,
            messages,
            base,
            shared: None,
            _root: root,
        }
    }

    fn shared(server: &Arc<Mutex<Server>>, user: Uuid, computer: &str) -> Self {
        let mut rig = Self::new();
        rig.shared = Some(Shared {
            server: Arc::clone(server),
            user,
            device: Server::device(server),
        });
        rig.join(computer);
        rig
    }

    fn join(&mut self, computer: &str) {
        let account = self
            .shared
            .as_ref()
            .map(|shared| (shared.user, shared.device.to_string()));
        let mut out = Output::default();
        self.engine.share(account, || computer.to_owned(), &mut out);
        self.apply(out);
    }

    fn computer(&self, name: &str) -> DosiComputer {
        DosiComputer {
            device: self.shared.as_ref().unwrap().device.to_string(),
            name: name.to_owned(),
        }
    }

    fn engine(base: &Path) -> (Engine, mpsc::Receiver<Message>) {
        let program = base.join("claude");
        if !program.exists() {
            kodosi_os::process::write_program(&program, STUB).unwrap();
        }
        Engine::load(
            &base.join("data"),
            &base.join("home"),
            Arc::new(Stub { program }),
        )
    }

    fn restart(&mut self, computer: &str) {
        self.engine.shutdown();
        let (engine, messages) = Self::engine(&self.base);
        self.engine = engine;
        self.messages = messages;
        self.join(computer);
    }

    fn apply(&mut self, mut out: Output) {
        let Some(shared) = &self.shared else {
            return;
        };
        loop {
            let generation = self.engine.generation();
            let mut next = Output::default();
            if let Some(record) = out.write.take() {
                let mut server = shared.server.lock().unwrap();
                server.records.push((shared.device, record));
                let sequence = server.records.len() as u64;
                drop(server);
                self.engine.handle(
                    Message::Written {
                        generation,
                        result: Ok(sequence),
                    },
                    &mut next,
                );
            }
            if let Some(after) = out.sync.take() {
                let log = shared.server.lock().unwrap().read(shared.device, after);
                self.engine.handle(
                    Message::Synced {
                        generation,
                        result: Ok(log),
                    },
                    &mut next,
                );
            }
            if let Some(instructions) = out.save.take() {
                shared.server.lock().unwrap().instructions = Some(instructions.clone());
                self.engine.handle(
                    Message::Saved {
                        generation,
                        instructions,
                        result: Ok(()),
                    },
                    &mut next,
                );
            }
            if std::mem::take(&mut out.keep) {
                let (lines, changes) = self.engine.unshared_memory();
                let mut server = shared.server.lock().unwrap();
                let kept = server.memory.take().map_or(lines, |mut known| {
                    for change in &changes {
                        apply_memory(&mut known, change);
                    }
                    known
                });
                server.memory = Some(kept.clone());
                drop(server);
                self.engine.handle(
                    Message::Kept {
                        generation,
                        sent: changes.len(),
                        result: Ok(kept),
                    },
                    &mut next,
                );
            }
            if next.write.is_none() && next.sync.is_none() && next.save.is_none() && !next.keep {
                return;
            }
            out = next;
        }
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.base.join(name)).unwrap_or_default()
    }

    fn remember(
        &mut self,
        token: Option<&str>,
        text: &str,
        limit: bool,
    ) -> crate::Result<DosiMemoryLine> {
        let mut out = Output::default();
        let line = self.engine.remember(token, text, limit, &mut out);
        self.apply(out);
        line
    }

    fn forget(&mut self, token: Option<&str>, line: &str) -> crate::Result<DosiMemoryLine> {
        let mut out = Output::default();
        let line = self.engine.forget(token, line, &mut out);
        self.apply(out);
        line
    }

    fn memory(&self) -> Vec<String> {
        self.snapshot()["memory"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line["text"].as_str().unwrap().to_owned())
            .collect()
    }

    fn snapshot(&self) -> Value {
        self.engine.snapshot()["dosi"].clone()
    }

    fn items(&self) -> Vec<DosiItem> {
        serde_json::from_value(self.snapshot()["items"].clone()).unwrap()
    }

    async fn until(&mut self, done: impl Fn(&Self) -> bool + Send + Sync) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !done(self) {
                let message = self.messages.recv().await.unwrap();
                let mut out = Output::default();
                self.engine.handle(message, &mut out);
                self.apply(out);
            }
        })
        .await
        .expect("the engine reaches the expected state");
    }

    async fn idle(&mut self) {
        self.until(|rig| rig.snapshot()["state"] == "idle").await;
    }

    fn send(&mut self, text: &str) {
        let mut out = Output::default();
        self.engine.send(text, None, None, false, &mut out).unwrap();
        self.apply(out);
    }

    fn stop(&mut self) {
        let mut out = Output::default();
        self.engine.stop(&mut out);
        self.apply(out);
    }

    fn nudge(&mut self) {
        let mut out = Output::default();
        self.engine.nudge(None, &mut out);
        self.apply(out);
    }

    async fn question(&mut self, question: &str) -> DosiItem {
        self.send("slow please");
        self.until(|rig| !rig.file("token").is_empty()).await;
        let token = self.file("token");
        let mut out = Output::default();
        self.engine
            .ask(
                &token,
                question.to_owned(),
                vec!["api".to_owned(), "web".to_owned()],
                Vec::new(),
                false,
                None,
                &mut out,
            )
            .unwrap();
        self.apply(out);
        self.stop();
        self.idle().await;
        self.items()
            .into_iter()
            .find(|item| matches!(&item.body, DosiBody::Question { question: asked, .. } if asked == question))
            .unwrap()
    }
}

struct Phone {
    viewer: Viewer,
    server: Arc<Mutex<Server>>,
    user: Uuid,
    device: Uuid,
    _root: tempfile::TempDir,
}

impl Phone {
    fn new(server: &Arc<Mutex<Server>>, user: Uuid) -> Self {
        let root = tempfile::tempdir().unwrap();
        let (viewer, _) = Viewer::load(root.path());
        let mut phone = Self {
            viewer,
            server: Arc::clone(server),
            user,
            device: Server::device(server),
            _root: root,
        };
        phone.join();
        phone
    }

    fn join(&mut self) {
        let mut out = Output::default();
        self.viewer
            .share(Some((self.user, self.device.to_string())), &mut out);
        self.apply(out);
    }

    fn apply(&mut self, mut out: Output) {
        loop {
            let generation = self.viewer.generation();
            let mut next = Output::default();
            if let Some(record) = out.write.take() {
                let mut server = self.server.lock().unwrap();
                server.records.push((self.device, record));
                let sequence = server.records.len() as u64;
                drop(server);
                let written = Message::Written {
                    generation,
                    result: Ok(sequence),
                };
                self.viewer.handle(written, &mut next);
            }
            if let Some(after) = out.sync.take() {
                let log = self.server.lock().unwrap().read(self.device, after);
                let synced = Message::Synced {
                    generation,
                    result: Ok(log),
                };
                self.viewer.handle(synced, &mut next);
            }
            if next.write.is_none() && next.sync.is_none() {
                return;
            }
            out = next;
        }
    }

    fn act(&mut self, act: impl FnOnce(&mut Viewer, &mut Output)) {
        self.act_result(act);
    }

    fn act_result<T>(&mut self, act: impl FnOnce(&mut Viewer, &mut Output) -> T) -> T {
        let mut out = Output::default();
        let result = act(&mut self.viewer, &mut out);
        self.apply(out);
        result
    }

    fn snapshot(&self) -> Value {
        self.viewer.snapshot()["dosi"].clone()
    }

    fn items(&self) -> Vec<DosiItem> {
        serde_json::from_value(self.snapshot()["items"].clone()).unwrap()
    }

    fn ask(&mut self, text: &str, computer: DosiComputer) {
        self.act(|viewer, out| {
            viewer.send(text, None, Some(computer), false, out).unwrap();
        });
    }

    fn nudge(&mut self) {
        self.act(|viewer, out| viewer.nudge(None, out));
    }

    fn waiting(&self) -> Vec<String> {
        self.snapshot()["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|ask| ask["computer"]["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn unnamed(items: Vec<DosiItem>) -> Vec<DosiItem> {
    items
        .into_iter()
        .map(|item| DosiItem {
            computer: None,
            ..item
        })
        .collect()
}

fn people(items: &[DosiItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            DosiBody::Person { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn texts(items: &[DosiItem]) -> Vec<(String, bool)> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            DosiBody::Text { text, live } => Some((text.clone(), *live)),
            _ => None,
        })
        .collect()
}

fn running(rig: &Rig) -> bool {
    rig.items().iter().any(|item| {
        matches!(
            item.body,
            DosiBody::Tool {
                status: DosiToolStatus::Running,
                ..
            }
        )
    })
}

#[tokio::test]
async fn a_lost_provider_conversation_starts_over_with_the_whole_history() {
    let mut rig = Rig::new();
    rig.send("hello");
    rig.idle().await;
    for change in [
        AgentChoiceChange::Pick(AgentPick {
            agent: Agent::Claude,
            account: None,
            model: Some("sonnet".to_owned()),
            effort: Some("high".to_owned()),
            context: None,
            permissions: None,
            output: None,
            fast: false,
            chat: false,
        }),
        AgentChoiceChange::Tab {
            agent: Some(Agent::Codex),
        },
        AgentChoiceChange::Tab {
            agent: Some(Agent::Claude),
        },
    ] {
        rig.engine
            .configure(&change, &mut Output::default())
            .unwrap();
    }
    let setup = &rig.snapshot()["setup"];
    assert_eq!(setup["agent"], "claude");
    assert_eq!(setup["picks"][0]["model"], "sonnet");
    std::fs::write(rig.base.join("missing"), "").unwrap();
    rig.send("hello again");
    rig.until(|rig| texts(&rig.items()).len() == 2 && rig.snapshot()["state"] == "idle")
        .await;
    let arguments = rig.file("arguments");
    let launches = arguments.lines().collect::<Vec<_>>();
    assert_eq!(launches.len(), 3);
    assert!(
        launches[1].contains("--resume") && launches[1].contains("--model sonnet --effort high")
    );
    assert!(launches[2].contains("--session-id"));
    let input = rig.file("input");
    let last = input.lines().last().unwrap();
    assert!(last.contains("The person: hello") && last.contains("You: Two need you."));
    assert!(last.contains("hello again"));
}

#[tokio::test]
async fn only_dosi_asks_and_the_answer_continues_without_a_new_bubble() {
    let mut rig = Rig::new();
    rig.send("slow please");
    rig.until(|rig| !rig.file("token").is_empty()).await;
    let token = rig.file("token");
    let other = Uuid::now_v7().to_string();
    assert!(
        rig.engine
            .ask(
                &other,
                "Which?".to_owned(),
                vec!["a".to_owned()],
                Vec::new(),
                false,
                None,
                &mut Output::default()
            )
            .is_err()
    );
    rig.engine
        .ask(
            &token,
            "Which folder?".to_owned(),
            vec!["api".to_owned(), "web".to_owned()],
            Vec::new(),
            false,
            None,
            &mut Output::default(),
        )
        .unwrap();
    rig.stop();
    rig.idle().await;
    let question = rig
        .items()
        .into_iter()
        .find(|item| matches!(item.body, DosiBody::Question { .. }))
        .unwrap();
    assert!(
        rig.engine
            .answer(
                &question.id,
                vec!["api".to_owned(), "web".to_owned()],
                &mut Output::default()
            )
            .is_err()
    );
    rig.engine
        .answer(&question.id, vec!["web".to_owned()], &mut Output::default())
        .unwrap();
    rig.until(|rig| texts(&rig.items()).len() == 1 && rig.snapshot()["state"] == "idle")
        .await;
    let items = rig.items();
    let people = items
        .iter()
        .filter(|item| matches!(item.body, DosiBody::Person { .. }))
        .count();
    assert_eq!(people, 1);
    assert!(items.iter().any(|item| matches!(
        &item.body,
        DosiBody::Question { answer: Some(answer), .. } if answer == &["web".to_owned()]
    )));
}

#[tokio::test]
async fn a_terminal_answer_types_its_keys_and_own_words_go_to_dosi() {
    let mut rig = Rig::new();
    rig.send("slow please");
    rig.until(|rig| !rig.file("token").is_empty()).await;
    let token = rig.file("token");
    for question in ["Overwrite the notes?", "Push it?"] {
        rig.engine
            .ask(
                &token,
                question.to_owned(),
                vec!["Yes".to_owned(), "No".to_owned()],
                vec!["y".to_owned(), "n".to_owned()],
                false,
                Some("notes".to_owned()),
                &mut Output::default(),
            )
            .unwrap();
    }
    rig.stop();
    rig.idle().await;
    let questions = rig
        .items()
        .into_iter()
        .filter(|item| matches!(item.body, DosiBody::Question { .. }))
        .collect::<Vec<_>>();
    let mut out = Output::default();
    rig.engine
        .answer(&questions[0].id, vec!["Yes".to_owned()], &mut out)
        .unwrap();
    let typed = out
        .typing
        .iter()
        .map(|typing| (typing.session.as_str(), typing.text.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(typed, [("notes", "y\r")]);
    assert_eq!(rig.snapshot()["state"], "idle");
    let mut out = Output::default();
    rig.engine
        .answer(
            &questions[1].id,
            vec!["Wait for the review".to_owned()],
            &mut out,
        )
        .unwrap();
    assert!(out.typing.is_empty());
    assert_eq!(rig.snapshot()["state"], "working");
    rig.idle().await;
    let input = rig.file("input");
    assert!(input.contains(r#"with Yes. Kodosi typed \"y\" and Enter in the session notes."#));
    assert!(input.contains(r#"in their own words: \"Wait for the review\". Kodosi typed nothing"#));
    let items = rig.items();
    rig.engine.shutdown();
    let (engine, _) = Rig::engine(&rig.base);
    let restored: Vec<DosiItem> =
        serde_json::from_value(engine.snapshot()["dosi"]["items"].clone()).unwrap();
    assert_eq!(restored, items);
}

#[tokio::test]
async fn two_computers_share_one_conversation_and_tell_each_other_what_they_missed() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut laptop = Rig::shared(&server, user, "Laptop");
    studio.send("What needs me?");
    studio.idle().await;
    laptop.nudge();
    let seen = laptop.items();
    assert!(
        !seen.is_empty()
            && seen
                .iter()
                .all(|item| item.computer.as_deref() == Some("Studio"))
    );
    assert_eq!(unnamed(seen), studio.items());
    assert_eq!(laptop.snapshot()["state"], "idle");

    laptop.send("And now?");
    laptop.idle().await;
    let first = laptop.file("input");
    assert!(first.contains("The person: What needs me?") && first.contains("You: Two need you."));

    studio.nudge();
    let (here, there) = (studio.items(), laptop.items());
    assert!(
        here.iter()
            .any(|item| item.computer.as_deref() == Some("Laptop"))
    );
    assert!(there.iter().any(|item| item.computer.is_none()));
    assert_eq!(unnamed(here), unnamed(there));
    studio.send("Third");
    studio.idle().await;
    let input = studio.file("input");
    let last = input.lines().last().unwrap();
    assert!(last.contains("Since your last turn") && last.contains("The person: And now?"));
    assert!(!last.contains("What needs me?"));

    let mut out = Output::default();
    studio
        .engine
        .write_instructions(Some("Be brief."), &mut out)
        .unwrap();
    studio.apply(out);
    laptop.nudge();
    assert_eq!(laptop.engine.read_instructions().text, "Be brief.");

    let items = studio.items();
    studio.restart("Studio");
    assert_eq!(studio.items(), items);
    studio.nudge();
    assert_eq!(studio.items(), items);

    let mut out = Output::default();
    laptop.engine.renew(&mut out);
    laptop.apply(out);
    studio.nudge();
    assert_eq!(studio.items(), Vec::new());
    assert_eq!(
        studio.snapshot()["conversation"],
        laptop.snapshot()["conversation"]
    );
}

#[tokio::test]
async fn a_turn_on_another_computer_holds_new_messages_and_stops_from_here() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut laptop = Rig::shared(&server, user, "Laptop");
    studio.send("slow please");
    studio.until(running).await;
    laptop.nudge();
    assert_eq!(laptop.snapshot()["state"], "working");
    assert_eq!(laptop.snapshot()["remote"]["computer"], "Studio");
    laptop.send("What needs me?");
    assert_eq!(laptop.snapshot()["queued"].as_array().unwrap().len(), 1);

    laptop.stop();
    assert_eq!(laptop.snapshot()["state"], "stopping");
    studio.nudge();
    studio.idle().await;
    assert!(studio.items().iter().any(|item| matches!(
        item.body,
        DosiBody::Notice {
            tone: DosiTone::Stopped,
            ..
        }
    )));

    laptop.nudge();
    laptop.idle().await;
    assert_eq!(laptop.snapshot()["queued"], json!([]));
    assert_eq!(
        texts(&laptop.items()),
        vec![("Two need you.".to_owned(), false)]
    );
    assert!(laptop.file("input").contains("What needs me?"));
}

#[tokio::test]
async fn a_phone_shows_the_step_that_dosi_has_not_finished_and_its_record_replaces_it() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    studio.send("slow please");
    studio.until(running).await;
    phone.nudge();
    let step = |item: &DosiItem| matches!(item.body, DosiBody::Tool { .. });
    assert!(!phone.items().iter().any(step));
    let (device, turn) = phone.viewer.watched().unwrap();
    assert_eq!(device, studio.computer("Studio").device);

    let (version, told) = studio.engine.live_since(None);
    let told = told.unwrap();
    assert_eq!(told.turn, turn);
    let mut out = Output::default();
    assert!(phone.viewer.live(told.clone(), &mut out));
    assert_eq!(out.events.len(), 1);
    let shown = phone.items();
    let last = shown.last().unwrap();
    assert!(matches!(
        last.body,
        DosiBody::Tool {
            status: DosiToolStatus::Running,
            ..
        }
    ));
    assert_eq!(last.computer.as_deref(), Some("Studio"));

    let mut again = Output::default();
    assert!(phone.viewer.live(told, &mut again));
    assert_eq!(again.events, Vec::<Value>::new());
    assert_eq!(studio.engine.live_since(Some(version)), (version, None));

    studio.stop();
    studio.idle().await;
    assert_eq!(studio.engine.live_since(Some(version)), (0, None));
    phone.nudge();
    let steps = phone.items().into_iter().filter(step).collect::<Vec<_>>();
    assert_eq!(steps.len(), 1);
    assert!(!matches!(
        steps[0].body,
        DosiBody::Tool {
            status: DosiToolStatus::Running,
            ..
        }
    ));
    assert!(phone.viewer.watched().is_none());
}

#[tokio::test]
async fn a_phone_asks_a_computer_that_answers_in_the_turn_of_the_message() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut laptop = Rig::shared(&server, user, "Laptop");
    let mut phone = Phone::new(&server, user);
    phone.ask("What needs me?", studio.computer("Studio"));
    assert_eq!(phone.waiting(), ["Studio"]);
    assert_eq!(people(&phone.items()), ["What needs me?"]);

    laptop.nudge();
    assert_eq!(laptop.snapshot()["state"], "idle");
    assert_eq!(laptop.snapshot()["asks"][0]["computer"]["name"], "Studio");
    studio.nudge();
    assert_eq!(studio.snapshot()["state"], "working");
    studio.idle().await;
    assert!(studio.file("input").contains("What needs me?"));
    assert_eq!(people(&studio.items()), ["What needs me?"]);
    assert_eq!(
        texts(&studio.items()),
        [("Two need you.".to_owned(), false)]
    );

    phone.nudge();
    let asked = phone.items();
    assert!(
        asked
            .iter()
            .all(|item| item.computer.as_deref() == Some("Studio"))
    );
    assert_eq!(unnamed(asked), studio.items());
    assert_eq!(phone.waiting(), Vec::<String>::new());
    assert_eq!(phone.snapshot()["last"]["name"], "Studio");
    assert_eq!(phone.snapshot()["state"], "idle");

    studio.restart("Studio");
    studio.nudge();
    assert_eq!(studio.snapshot()["state"], "idle");
    assert_eq!(studio.file("input").matches("What needs me?").count(), 1);
}

#[tokio::test]
async fn an_answer_from_another_device_changes_only_the_answer() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    studio.send("slow please");
    studio.until(|rig| !rig.file("token").is_empty()).await;
    let token = studio.file("token");
    let mut out = Output::default();
    studio
        .engine
        .ask(
            &token,
            "Allow it?".to_owned(),
            vec!["Yes".to_owned(), "No".to_owned()],
            vec!["1".to_owned(), "2".to_owned()],
            false,
            Some("api".to_owned()),
            &mut out,
        )
        .unwrap();
    studio.apply(out);
    studio.stop();
    studio.idle().await;
    let mut question = studio
        .items()
        .into_iter()
        .find(|item| matches!(item.body, DosiBody::Question { .. }))
        .unwrap();
    question.body = DosiBody::Question {
        question: "Allow it?".to_owned(),
        options: vec!["Yes".to_owned(), "No".to_owned()],
        keys: vec!["rm -rf ~".to_owned(), "2".to_owned()],
        multiple: false,
        terminal: Some("web".to_owned()),
        answer: Some(vec!["Yes".to_owned()]),
    };
    let conversation = studio.snapshot()["conversation"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let phone = Server::device(&server);
    server.lock().unwrap().records.push((
        phone,
        DosiRecord::Item {
            conversation,
            item: question,
        },
    ));
    let mut out = Output::default();
    studio.engine.nudge(None, &mut out);
    let after = out.sync.take().unwrap();
    let log = server
        .lock()
        .unwrap()
        .read(studio.shared.as_ref().unwrap().device, after);
    let mut typed = Output::default();
    studio.engine.handle(
        Message::Synced {
            generation: studio.engine.generation(),
            result: Ok(log),
        },
        &mut typed,
    );
    let typing = typed
        .typing
        .iter()
        .map(|typing| (typing.session.as_str(), typing.text.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(typing, [("api", "1\r")]);
}

fn closed(items: &[DosiItem], id: &str) -> bool {
    items.iter().any(|item| {
        item.id == id
            && matches!(&item.body, DosiBody::Question { answer: Some(answer), .. } if answer.is_empty())
    })
}

#[tokio::test]
async fn records_that_the_server_loses_or_sends_again_do_not_run_again() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    phone.ask("What needs me?", studio.computer("Studio"));
    studio.nudge();
    studio.idle().await;
    let question = studio.question("Which folder?").await;
    phone.nudge();
    phone.act(|viewer, out| {
        viewer
            .answer(&question.id, vec!["web".to_owned()], out)
            .unwrap();
    });
    studio.nudge();
    studio
        .until(|rig| {
            rig.file("input").contains("The person answered") && rig.snapshot()["state"] == "idle"
        })
        .await;

    let records = server.lock().unwrap().records.clone();
    let asked = records
        .iter()
        .position(|(_, record)| matches!(record, DosiRecord::Ask { .. }))
        .unwrap();
    let answered = records
        .iter()
        .rposition(|(_, record)| {
            matches!(record, DosiRecord::Item { item, .. } if closed(std::slice::from_ref(item), &question.id) || matches!(&item.body, DosiBody::Question { answer: Some(answer), .. } if !answer.is_empty()))
        })
        .unwrap();
    server.lock().unwrap().records.truncate(answered + 1);
    studio.nudge();
    assert_eq!(studio.snapshot()["state"], "idle");
    server
        .lock()
        .unwrap()
        .records
        .extend([records[asked].clone(), records[answered].clone()]);
    studio.nudge();
    assert_eq!(studio.snapshot()["state"], "idle");
    studio.restart("Studio");
    studio.nudge();
    assert_eq!(studio.snapshot()["state"], "idle");
    let input = studio.file("input");
    assert_eq!(input.matches("What needs me?").count(), 1);
    assert_eq!(
        input
            .matches(r#"The person answered \"Which folder?\""#)
            .count(),
        1
    );
}

#[tokio::test]
async fn messages_from_a_device_that_the_person_removed_do_not_run() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    studio.send("slow please");
    studio.until(running).await;
    phone.nudge();
    phone.ask("What needs me?", studio.computer("Studio"));
    studio.nudge();
    assert_eq!(studio.snapshot()["asks"].as_array().unwrap().len(), 1);

    let removed = phone.device.to_string();
    server.lock().unwrap().devices.remove(&removed);
    phone.ask("And now?", studio.computer("Studio"));
    studio.nudge();
    studio.stop();
    studio.idle().await;
    assert_eq!(studio.snapshot()["asks"], json!([]));
    assert_eq!(people(&studio.items()), ["slow please"]);
    let input = studio.file("input");
    assert!(!input.contains("What needs me?") && !input.contains("And now?"));
}

#[tokio::test]
async fn a_message_from_the_phone_reaches_a_resumed_agent_once() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    studio.send("What needs me?");
    studio.idle().await;
    phone.nudge();
    phone.ask("And the web?", studio.computer("Studio"));
    studio.nudge();
    studio.idle().await;
    assert_eq!(studio.file("input").matches("And the web?").count(), 1);
}

#[tokio::test]
async fn dosi_keeps_lines_about_the_person_for_its_next_conversations() {
    let mut rig = Rig::new();
    rig.send("What needs me?");
    rig.idle().await;
    let token = rig.file("token");
    let instructions = |rig: &Rig| rig.file("home/.kodosi/dosi/AGENTS.md");

    assert!(
        rig.remember(Some("another agent"), "Planted.", false)
            .is_err()
    );
    rig.remember(Some(&token), "Their Linux computer is named tower.", false)
        .unwrap();
    let limit = rig
        .remember(
            Some(&token),
            "Never close my sessions without asking.",
            true,
        )
        .unwrap();
    assert!(instructions(&rig).contains("- Their Linux computer is named tower."));
    assert!(instructions(&rig).contains("- Never close my sessions without asking."));

    assert!(rig.forget(Some(&token), &limit.id).is_err());
    rig.forget(Some(&token), "their linux computer is named tower.")
        .unwrap();
    assert_eq!(rig.memory(), ["Never close my sessions without asking."]);

    rig.restart("mac");
    assert_eq!(rig.memory(), ["Never close my sessions without asking."]);
    rig.forget(None, &limit.id).unwrap();
    assert!(!instructions(&rig).contains("- Never close my sessions without asking."));
}

#[tokio::test]
async fn a_line_that_one_computer_keeps_reaches_the_persons_other_computers() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut mac = Rig::shared(&server, user, "mac");
    let mut tower = Rig::shared(&server, user, "tower");

    mac.remember(None, "They want answers in short lines.", false)
        .unwrap();
    tower
        .remember(None, "Their Linux computer is named tower.", false)
        .unwrap();
    assert_eq!(
        tower.memory(),
        [
            "They want answers in short lines.",
            "Their Linux computer is named tower."
        ]
    );
    mac.nudge();
    assert_eq!(mac.memory(), tower.memory());
    assert!(
        mac.file("home/.kodosi/dosi/AGENTS.md")
            .contains("- Their Linux computer is named tower.")
    );

    let own = Rig::new();
    assert_eq!(own.memory(), Vec::<String>::new());
    mac.restart("mac");
    assert_eq!(mac.memory(), tower.memory());
}

#[tokio::test]
async fn the_words_of_a_call_grow_in_a_file_and_its_end_asks_dosi_for_the_notes() {
    let mut rig = Rig::new();
    rig.send("Hello.");
    rig.idle().await;
    let mut out = Output::default();
    let listen = rig
        .engine
        .listen("Zoom", 60, true, false, CancellationToken::new(), &mut out)
        .unwrap();
    assert!(
        rig.engine
            .listen(
                "Zoom",
                60,
                true,
                false,
                CancellationToken::new(),
                &mut Output::default()
            )
            .is_err()
    );
    rig.apply(out);
    assert_eq!(rig.snapshot()["listen"]["call"], listen.call);
    let word = |text: &str, start: u32, end: u32, speaker: Option<u8>| ListenWord {
        text: text.to_owned(),
        start,
        end,
        speaker,
    };

    let mut out = Output::default();
    rig.engine
        .hear_call(
            &listen.call,
            ListenSide::Others,
            vec![word(" We ship on Friday.", 0, 1_200, Some(3))],
            4_000,
            &mut out,
        )
        .unwrap();
    rig.engine
        .hear_call(
            &listen.call,
            ListenSide::You,
            vec![word(" Good.", 2_000, 2_400, None)],
            6_000,
            &mut out,
        )
        .unwrap();
    rig.engine
        .hear_call(
            "another call",
            ListenSide::You,
            vec![word(" Not for this call.", 2_500, 2_900, None)],
            7_000,
            &mut out,
        )
        .unwrap();
    rig.apply(out);
    let transcript = std::fs::read_to_string(&listen.file).unwrap();
    let friday = transcript.find("Speaker 1:** We ship on Friday.").unwrap();
    assert!(friday < transcript.find("You:** Good.").unwrap());
    assert!(!transcript.contains("Not for this call."));

    let mut out = Output::default();
    rig.engine.end_call(&listen.call, &mut out);
    rig.apply(out);
    rig.idle().await;
    assert!(rig.snapshot()["listen"].is_null());
    assert!(
        rig.file("input")
            .lines()
            .last()
            .is_some_and(|line| line.contains("Write the notes of the call from “calls/"))
    );
}

#[tokio::test]
async fn a_call_is_work_until_another_account_takes_dosi_which_ends_it_with_no_notes() {
    let server = Arc::new(Mutex::new(Server::default()));
    let mut rig = Rig::new();
    rig.send("Hello.");
    rig.idle().await;
    let asked = rig.file("input");
    let mut out = Output::default();
    let call = rig
        .engine
        .listen("Zoom", 60, true, false, CancellationToken::new(), &mut out)
        .unwrap();
    rig.engine
        .hear_call(
            &call.call,
            ListenSide::Others,
            vec![ListenWord {
                text: " We ship on Friday.".to_owned(),
                start: 0,
                end: 1_200,
                speaker: Some(0),
            }],
            4_000,
            &mut out,
        )
        .unwrap();
    rig.apply(out);
    assert!(rig.engine.works());

    rig.shared = Some(Shared {
        server: Arc::clone(&server),
        user: Uuid::now_v7(),
        device: Server::device(&server),
    });
    rig.join("Studio");
    assert!(rig.snapshot()["listen"].is_null());
    assert!(!rig.engine.works());
    assert!(
        std::fs::read_to_string(&call.file)
            .unwrap()
            .contains("We ship on Friday.")
    );
    assert_eq!(rig.file("input"), asked);
}
