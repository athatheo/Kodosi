use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::agents::{Agent, AgentChoiceChange, AgentPick, Runner};
use crate::dosi::{
    DosiAgent, DosiBody, DosiComputer, DosiEntry, DosiItem, DosiLog, DosiRecord, DosiTone,
    DosiToolStatus, DosiVoice, Failure, Message, Output, SharedText, Viewer, WorkspaceEdit,
    engine::{Answer, Engine, Runners},
};

const STUB: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s' "$*" | tr '\n' ' ' >> "$here/arguments"
printf '\n' >> "$here/arguments"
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
    instructions: Option<SharedText>,
    memory: Option<SharedText>,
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

    fn instruct(&mut self, text: &str) {
        let mut out = Output::default();
        self.engine
            .write_instructions(Some(text), &mut out)
            .unwrap();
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
            for edit in out.saves {
                match edit.clone() {
                    WorkspaceEdit::Instructions(text) => {
                        shared.server.lock().unwrap().instructions = Some(SharedText { text });
                    }
                    WorkspaceEdit::Memory(text) => {
                        shared.server.lock().unwrap().memory = Some(SharedText { text });
                    }
                }
                self.engine.handle(
                    Message::Saved {
                        generation,
                        edit,
                        result: Ok(()),
                    },
                    &mut next,
                );
            }
            if next.write.is_none() && next.sync.is_none() && next.saves.is_empty() {
                return;
            }
            out = next;
        }
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.base.join(name)).unwrap_or_default()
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
        self.engine
            .send(text, vec![], None, None, None, &mut out)
            .unwrap();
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
        let parent = kodosi_os::fs::canonicalize(&std::env::temp_dir()).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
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

    fn without_storage(&mut self, run: impl FnOnce(&mut Self)) {
        let shared = self._root.path().join("dosi/shared");
        let saved = shared.with_extension("saved");
        std::fs::rename(&shared, &saved).unwrap();
        std::fs::write(&shared, b"unavailable").unwrap();
        run(self);
        std::fs::remove_file(&shared).unwrap();
        std::fs::rename(saved, shared).unwrap();
    }

    fn restart(&mut self) {
        (self.viewer, _) = Viewer::load(self._root.path());
        self.join();
    }

    fn submit(&mut self, text: &str, target: &Rig, voice: Option<DosiVoice>) -> Output {
        let mut out = Output::default();
        self.viewer
            .send(
                text,
                vec![],
                None,
                Some(target.computer("Studio")),
                voice,
                &mut out,
            )
            .unwrap();
        out
    }

    fn store(&self, record: DosiRecord) -> u64 {
        let mut server = self.server.lock().unwrap();
        server.records.push((self.device, record));
        server.records.len() as u64
    }

    fn written(&mut self, result: Result<u64, Failure>) -> Output {
        let mut out = Output::default();
        let generation = self.viewer.generation();
        self.viewer
            .handle(Message::Written { generation, result }, &mut out);
        out
    }

    fn accept(&mut self, record: DosiRecord) -> Output {
        let sequence = self.store(record);
        self.written(Ok(sequence))
    }

    fn reject(&mut self, retry: bool) -> Output {
        self.written(Err(Failure {
            retry,
            message: crate::text::Text::plain("Delivery failed"),
        }))
    }

    fn apply(&mut self, mut out: Output) {
        loop {
            let generation = self.viewer.generation();
            let mut next = Output::default();
            if let Some(record) = out.write.take() {
                next = self.accept(record);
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
            viewer
                .send(text, vec![], None, Some(computer), None, out)
                .unwrap();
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
            DosiBody::Person { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn texts(items: &[DosiItem]) -> Vec<(String, bool)> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            DosiBody::Text { text, live, .. } => Some((text.clone(), *live)),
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

fn failed(item: &DosiItem) -> bool {
    matches!(
        &item.body,
        DosiBody::Notice {
            tone: DosiTone::Failed,
            ..
        }
    )
}

#[tokio::test]
async fn a_withdrawal_that_failed_to_upload_survives_a_restart() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    phone.ask("withdraw this", studio.computer("Studio"));
    let id = phone.items()[0].id.clone();
    let mut out = Output::default();
    phone.viewer.unqueue(&id, &mut out).unwrap();
    assert!(matches!(out.write, Some(DosiRecord::Stop { .. })));
    phone.reject(true);
    let mut snapshot = phone.snapshot();
    crate::text::render(&mut snapshot, crate::text::Language::English);
    assert!(snapshot["asks"][0]["cancellation"].is_string());
    assert_eq!(people(&phone.items()), ["withdraw this"]);
    phone.restart();
    phone.act(Viewer::retry_now);
    studio.nudge();
    studio.idle().await;
    assert!(!studio.file("input").contains("withdraw this"));
    assert!(phone.waiting().is_empty());
}

#[tokio::test]
async fn an_unconfirmed_stop_cannot_disappear_when_the_outbox_is_unwritable() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    phone.ask("still waiting", studio.computer("Studio"));
    let id = phone.items()[0].id.clone();
    phone.without_storage(|phone| {
        let mut out = Output::default();
        assert!(phone.viewer.unqueue(&id, &mut out).is_err());
        assert!(out.write.is_none());
        assert!(phone.snapshot()["asks"][0]["cancellation"].is_null());
    });
    phone.restart();
    assert_eq!(people(&phone.items()), ["still waiting"]);
    phone.act(|viewer, out| viewer.unqueue(&id, out).unwrap());
    assert!(phone.items().is_empty());
}

#[tokio::test]
async fn withdrawal_before_dispatch_keeps_typed_and_spoken_prompts_off_the_mac() {
    for voice in [Some(DosiVoice::Local), Some(DosiVoice::Soniox), None] {
        let server = Arc::new(Mutex::new(Server::default()));
        let user = Uuid::now_v7();
        let mut studio = Rig::shared(&server, user, "Studio");
        let mut phone = Phone::new(&server, user);
        let mut out = phone.submit("withdraw this", &studio, voice);
        let id = phone.items()[0].id.clone();
        phone.act(|v, out| v.unqueue(&id, out).unwrap());
        assert!(phone.waiting().is_empty());
        while let Some(record) = out.write.take() {
            out = phone.accept(record);
            studio.nudge();
            studio.idle().await;
        }
        assert!(!studio.file("input").contains("withdraw this"));
        assert!(people(&studio.items()).is_empty());
    }
}

#[tokio::test]
async fn withdrawal_during_a_write_or_backoff_does_not_retry_the_old_prompt_or_lose_the_next() {
    for cancel_first in [false, true] {
        let server = Arc::new(Mutex::new(Server::default()));
        let user = Uuid::now_v7();
        let mut studio = Rig::shared(&server, user, "Studio");
        let mut phone = Phone::new(&server, user);
        let begin = phone
            .submit("cancel me", &studio, Some(DosiVoice::Local))
            .write
            .unwrap();
        let writing = phone.accept(begin);
        assert!(matches!(writing.write, Some(DosiRecord::Ask { .. })));
        let id = phone.items()[0].id.clone();
        if !cancel_first {
            assert!(phone.reject(true).write.is_none());
        }
        phone.act(|v, out| v.unqueue(&id, out).unwrap());
        if cancel_first {
            let stop = phone.reject(true);
            phone.apply(stop);
        }
        phone.ask("keep me", studio.computer("Studio"));
        phone.act(Viewer::retry_now);
        studio.nudge();
        studio.idle().await;
        assert_eq!(people(&studio.items()), ["keep me"]);
        assert!(!studio.file("input").contains("cancel me"));
        assert_eq!(studio.file("input").matches("keep me").count(), 1);
    }
}

#[tokio::test]
async fn permanent_rejections_release_the_slot_and_keep_each_message_with_its_failure() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    for i in 0..crate::dosi::chat::MAX_WAITING {
        let mut out = phone.submit(&format!("rejected {i}"), &studio, None);
        if matches!(out.write, Some(DosiRecord::Begin { .. })) {
            out = phone.accept(out.write.unwrap());
        }
        let Some(DosiRecord::Ask { item, .. }) = out.write else {
            panic!("missing request")
        };
        let refused = phone.reject(false);
        assert!(refused.snapshot);
        phone.act(Viewer::retry_now);
        phone.nudge();
        assert!(phone.waiting().is_empty());
        assert!(phone.items().iter().any(|found| *found == item));
        assert!(
            phone
                .items()
                .iter()
                .any(|notice| failed(notice) && notice.turn == item.turn)
        );
    }
    phone.ask("hi", studio.computer("Studio"));
    studio.nudge();
    studio.idle().await;
    assert_eq!(people(&studio.items()), ["hi"]);
}

#[tokio::test]
async fn offline_requests_recover_in_order_only_for_the_sending_account_and_device() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    phone.submit("one", &studio, None);
    phone.submit("two", &studio, None);
    assert!(phone.reject(true).write.is_none());
    let device = phone.device;
    phone.device = Server::device(&server);
    phone.restart();
    assert!(phone.items().is_empty());
    phone.device = device;
    phone.user = Uuid::now_v7();
    phone.restart();
    assert!(phone.items().is_empty());
    assert!(server.lock().unwrap().records.is_empty());
    phone.user = user;
    phone.restart();
    assert_eq!(phone.waiting(), ["Studio", "Studio"]);
    phone.restart();
    studio.nudge();
    studio.idle().await;
    assert_eq!(people(&studio.items()), ["one", "two"]);
    phone.nudge();
    assert!(phone.waiting().is_empty());
}

#[tokio::test]
async fn restarting_during_a_write_reconciles_a_receipt_or_shows_uncertainty_without_replaying() {
    for received in [true, false] {
        let server = Arc::new(Mutex::new(Server::default()));
        let user = Uuid::now_v7();
        let mut studio = Rig::shared(&server, user, "Studio");
        let mut phone = Phone::new(&server, user);
        let begin = phone.submit("uncertain", &studio, None).write.unwrap();
        let request = phone.accept(begin).write.unwrap();
        if received {
            phone.store(request);
        }
        phone.submit("next", &studio, None);
        phone.restart();
        assert_eq!(people(&phone.items()), ["uncertain", "next"]);
        assert_eq!(phone.items().iter().any(failed), !received);
        assert_eq!(phone.waiting().len(), 1 + usize::from(received));
        studio.nudge();
        studio.idle().await;
        let expected = if received {
            vec!["uncertain", "next"]
        } else {
            vec!["next"]
        };
        assert_eq!(people(&studio.items()), expected);
        phone.restart();
        assert_eq!(phone.items().iter().any(failed), !received);
        assert_eq!(people(&phone.items()), ["uncertain", "next"]);
        let remote = server.lock().unwrap();
        let count = remote
            .records
            .iter()
            .filter(|(_, r)| matches!(r, DosiRecord::Ask { .. }))
            .count();
        assert_eq!(count, expected.len());
    }
}

#[tokio::test]
async fn restarting_before_the_failure_notice_is_saved_keeps_the_only_copy_of_a_request() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    let begin = phone.submit("keep this", &studio, None).write.unwrap();
    let request = phone.accept(begin).write.unwrap();
    let store = crate::dosi::store::Store::open(phone._root.path());
    let mut recovering = store.outbox(user, &phone.device.to_string());
    assert!(recovering.recovered(None).is_some());
    drop(recovering);
    phone.restart();
    assert_eq!(people(&phone.items()), ["keep this"]);
    assert!(phone.items().iter().any(failed));
    assert!(
        !server
            .lock()
            .unwrap()
            .records
            .iter()
            .any(|(_, record)| record == &request)
    );
}

#[tokio::test]
async fn a_failed_local_save_keeps_the_draft_out_of_both_the_log_and_the_queue() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    phone.without_storage(|phone| {
        let mut out = Output::default();
        let result = phone.viewer.send(
            "draft",
            vec![],
            None,
            Some(studio.computer("Studio")),
            None,
            &mut out,
        );
        assert!(result.is_err());
        assert!(out.write.is_none());
        assert!(phone.items().is_empty() && phone.waiting().is_empty());
    });
    phone.ask("retry", studio.computer("Studio"));
    phone.restart();
    assert_eq!(people(&phone.items()), ["retry"]);
    assert_eq!(server.lock().unwrap().records.len(), 2);
}

#[tokio::test]
async fn removing_a_computer_offline_keeps_its_failures_and_delivers_other_requests_in_order() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let studio = Rig::shared(&server, user, "Studio");
    let mut desk = Rig::shared(&server, user, "Desk");
    let mut phone = Phone::new(&server, user);
    phone.submit("private one", &studio, None);
    phone.submit("kept one", &desk, None);
    phone.submit("private two", &studio, None);
    phone.submit("kept two", &desk, None);
    phone.reject(true);
    server
        .lock()
        .unwrap()
        .devices
        .remove(&studio.computer("Studio").device);
    phone.restart();
    phone.act(Viewer::retry_now);
    phone.restart();
    assert_eq!(phone.items().iter().filter(|item| failed(item)).count(), 2);
    let log = server.lock().unwrap().read(phone.device, 0);
    let kept = desk.computer("Desk").device;
    assert!(log.entries.iter().all(|entry| !matches!(
        &entry.record, DosiRecord::Ask { computer, .. } if computer.device != kept
    )));
    desk.nudge();
    desk.idle().await;
    assert_eq!(people(&desk.items()), ["kept one", "kept two"]);
}

#[tokio::test]
async fn a_new_conversation_supersedes_undispatched_requests() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    let pending = phone.submit("old request", &studio, None);
    phone.act(Viewer::renew);
    phone.apply(pending);
    phone.ask("new request", studio.computer("Studio"));
    let log = server.lock().unwrap().read(phone.device, 0);
    assert_eq!(
        log.entries
            .iter()
            .filter(|e| matches!(&e.record, DosiRecord::Ask { .. }))
            .count(),
        1
    );
    studio.nudge();
    studio.idle().await;
    assert_eq!(people(&studio.items()), ["new request"]);
}

#[tokio::test]
async fn a_late_receipt_clears_the_local_failure_and_uses_the_original_turn() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    let begin = phone.submit("late receipt", &studio, None).write.unwrap();
    let request = phone.accept(begin).write.unwrap();
    let turn = phone.items()[0].turn.clone();
    phone.restart();
    assert!(phone.items().iter().any(failed));
    phone.store(request);
    phone.nudge();
    assert_eq!(phone.waiting(), ["Studio"]);
    assert_eq!(phone.items().len(), 1);
    assert_eq!(phone.items()[0].turn, turn);
    phone.restart();
    assert!(!phone.items().iter().any(failed));
}

#[tokio::test]
async fn a_failed_request_is_visible_here_but_never_part_of_another_agents_context() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let studio = Rig::shared(&server, user, "Studio");
    let mut laptop = Rig::shared(&server, user, "Laptop");
    let mut out = Output::default();
    laptop
        .engine
        .send(
            "never sent",
            vec![],
            None,
            Some(studio.computer("Studio")),
            None,
            &mut out,
        )
        .unwrap();
    let mut next = Output::default();
    let generation = laptop.engine.generation();
    let sequence = {
        let mut remote = server.lock().unwrap();
        let device = laptop.shared.as_ref().unwrap().device;
        remote.records.push((device, out.write.unwrap()));
        remote.records.len() as u64
    };
    laptop.engine.handle(
        Message::Written {
            generation,
            result: Ok(sequence),
        },
        &mut next,
    );
    laptop.engine.handle(
        Message::Written {
            generation,
            result: Err(Failure {
                retry: false,
                message: crate::text::Text::plain("Rejected"),
            }),
        },
        &mut Output::default(),
    );
    laptop.restart("Laptop");
    assert_eq!(people(&laptop.items()), ["never sent"]);
    laptop.send("current");
    laptop.idle().await;
    assert!(laptop.file("input").contains("current"));
    assert!(!laptop.file("input").contains("never sent"));
}

#[tokio::test]
async fn a_change_during_initial_sync_releases_a_queued_message_once() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let device = Server::device(&server);
    let mut rig = Rig::new();
    rig.shared = Some(Shared {
        server: Arc::clone(&server),
        user,
        device,
    });
    let mut out = Output::default();
    rig.engine
        .share(Some((user, device.to_string())), || "Mac".into(), &mut out);
    assert_eq!(out.sync, Some(0));
    let generation = rig.engine.generation();
    let mut failed = Output::default();
    rig.engine.handle(
        Message::Synced {
            generation,
            result: Err(Failure {
                message: text!("Project keys are still arriving."),
                retry: true,
            }),
        },
        &mut failed,
    );
    assert!(failed.snapshot);
    rig.send("hi");
    assert!(rig.snapshot()["syncProblem"].is_object());
    assert_eq!(rig.snapshot()["queued"][0]["text"], "hi");

    let mut changed = Output::default();
    rig.engine.nudge(Some(1), &mut changed);
    assert_eq!(changed.sync, Some(0));
    rig.apply(changed);
    rig.idle().await;
    rig.nudge();
    assert_eq!(rig.snapshot()["queued"], json!([]));
    assert!(rig.snapshot()["syncProblem"].is_null());
    assert_eq!(people(&rig.items()), ["hi"]);
    assert_eq!(rig.file("input").lines().count(), 1);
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
    let mut read_out = Output::default();
    assert_eq!(
        laptop.engine.read_instructions(&mut read_out).text,
        "Be brief."
    );

    let mut memory_out = Output::default();
    studio
        .engine
        .write_memory(Some("Prefers Rust and short replies."), &mut memory_out)
        .unwrap();
    studio.apply(memory_out);
    laptop.nudge();
    let mut read_memory_out = Output::default();
    assert_eq!(
        laptop.engine.read_memory(&mut read_memory_out).text,
        "Prefers Rust and short replies."
    );
    assert_eq!(
        laptop.file("home/.kodosi/dosi/MEMORY.md"),
        "Prefers Rust and short replies.\n"
    );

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
    assert_eq!(studio.snapshot()["workingHere"], true);
    assert_eq!(laptop.snapshot()["workingHere"], false);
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
async fn words_that_did_not_reach_the_server_go_at_once_when_the_network_is_back() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);

    let mut out = Output::default();
    let computer = studio.computer("Studio");
    phone
        .viewer
        .send(
            "What needs me?",
            Vec::new(),
            None,
            Some(computer),
            None,
            &mut out,
        )
        .unwrap();
    assert!(out.write.take().is_some());
    let written = Message::Written {
        generation: phone.viewer.generation(),
        result: Err(Failure {
            retry: true,
            message: crate::text::Text::plain("The network is not there."),
        }),
    };
    let mut out = Output::default();
    phone.viewer.handle(written, &mut out);
    assert!(out.write.is_none(), "the next try waits");

    phone.act(|viewer, out| {
        let generation = viewer.generation();
        viewer.handle(Message::Retry { generation }, out);
    });
    assert_eq!(phone.waiting(), ["Studio"]);
    studio.nudge();
    studio.idle().await;
    assert!(studio.file("input").contains("What needs me?"));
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
        keys: vec!["wrong key".to_owned(), "2".to_owned()],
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

fn conversation(snapshot: &Value) -> String {
    snapshot["conversation"]["id"].as_str().unwrap().to_owned()
}

fn closed(items: &[DosiItem], id: &str) -> bool {
    items.iter().any(|item| {
        item.id == id
            && matches!(&item.body, DosiBody::Question { answer: Some(answer), .. } if answer.is_empty())
    })
}

#[tokio::test]
async fn an_attachment_only_phone_turn_reads_the_copy_on_the_target_computer() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    let folder = studio.engine.input_folder();
    let receipt = crate::dosi::attachments::keep(
        folder.clone(),
        crate::terminal::SentFile::new(
            bytes::Bytes::from_static(b"only the file channel carries these bytes"),
            "the quote.txt".into(),
        )
        .unwrap(),
    )
    .await
    .unwrap();
    let device = studio.computer("Studio");
    phone.act(|viewer, out| {
        viewer
            .send("", vec![receipt.clone()], None, Some(device), None, out)
            .unwrap();
    });
    studio.nudge();
    studio.idle().await;
    let input = studio.file("input");
    assert!(input.contains(&receipt.sha256) && input.contains("the quote.txt"));
    let found = studio.engine.search("quote");
    assert_eq!(found.len(), 1);
    assert!(found[0].person && found[0].text.contains("[Kodosi] Attached files:"));
    let records = serde_json::to_string(&server.lock().unwrap().records).unwrap();
    assert!(!records.contains(folder.to_str().unwrap()));
    assert!(!records.contains("only the file channel carries"));
    phone.nudge();
    assert!(phone.items().iter().any(|item| matches!(&item.body, DosiBody::Person { text, attachments } if text.is_empty() && attachments == &[receipt.clone()])));
    let outside = crate::dosi::DosiAttachment {
        name: "../instructions".into(),
        ..receipt.clone()
    };
    assert!(crate::dosi::attachments::for_provider(&folder, &[outside]).is_err());
    assert!(
        crate::dosi::attachments::for_provider(
            &folder.with_file_name("another-account"),
            &[receipt]
        )
        .is_err()
    );
}

#[tokio::test]
async fn queued_attachments_and_context_belong_to_their_own_turn() {
    let mut rig = Rig::new();
    rig.send("slow first turn");
    rig.until(running).await;
    let file = crate::dosi::attachments::keep(
        rig.engine.input_folder(),
        crate::terminal::SentFile::new(
            bytes::Bytes::from_static(b"second input"),
            "parts.csv".into(),
        )
        .unwrap(),
    )
    .await
    .unwrap();
    let mut out = Output::default();
    rig.engine
        .send(
            "second turn",
            vec![file.clone()],
            Some("Second project".into()),
            None,
            None,
            &mut out,
        )
        .unwrap();
    rig.apply(out);
    assert_eq!(
        rig.snapshot()["queued"][0]["attachments"][0]["name"],
        "parts.csv"
    );
    assert!(!rig.file("input").contains(&file.sha256));
    rig.stop();
    rig.idle().await;
    let input = rig.file("input");
    let second = input
        .lines()
        .find(|line| line.contains("second turn"))
        .unwrap();
    assert!(second.contains("Second project") && second.contains(&file.sha256));
}

#[tokio::test]
async fn two_waiting_phone_messages_after_sleep_use_one_fresh_provider_conversation() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    studio.send("Keep this from last night");
    studio.idle().await;
    let first_launch = studio.file("arguments");
    let first_input = studio.file("input");
    let yesterday = crate::dosi::conversation::now() - 3 * 24 * 60 * 60 * 1000;
    let store = crate::dosi::store::Store::open(&studio.base.join("data"));
    let mut saved = store.load();
    saved.conversations[0].last_turn = Some(crate::dosi::store::TurnTime::began(yesterday));
    store.save(&saved);
    {
        let mut srv = server.lock().unwrap();
        srv.records
            .retain(|(_, record)| !matches!(record, DosiRecord::Turn { open: true, .. }));
        for (_, record) in &mut srv.records {
            if let DosiRecord::Item { item, .. } = record {
                item.at = yesterday;
            }
        }
    }

    std::fs::remove_file(studio.base.join(format!("data/dosi/shared/{user}.jsonl"))).unwrap();
    studio.restart("Studio");
    studio.engine.check_fresh();
    studio.engine.check_fresh();
    assert_eq!(studio.file("arguments"), first_launch);
    let mut phone = Phone::new(&server, user);
    let target = studio.computer("Studio");
    let mut out = Output::default();
    studio.engine.turn(false, &mut out);
    studio.apply(out);
    phone.ask("While Studio is off", target.clone());
    studio.nudge();
    let mut out = Output::default();
    studio.engine.turn(true, &mut out);
    studio.apply(out);
    assert_eq!(studio.file("arguments"), first_launch);
    phone.nudge();
    phone.ask("First message", target.clone());
    phone.ask("Second message", target);
    studio.nudge();
    studio.idle().await;
    assert_eq!(
        studio
            .items()
            .iter()
            .filter(|item| matches!(
                item.body,
                DosiBody::Notice {
                    tone: DosiTone::Fresh,
                    ..
                }
            ))
            .count(),
        1
    );
    let messages = studio.file("input");
    let input = messages.strip_prefix(&first_input).unwrap();
    assert!(input.contains("Keep this from last night"));
    assert!(input.contains("First message") && input.contains("Second message"));
    let launches = studio.file("arguments");
    let fresh = launches.strip_prefix(&first_launch).unwrap();
    assert_eq!(fresh.lines().count(), 1);
    assert!(fresh.contains("--session-id") && !fresh.contains("--resume"));
}

#[tokio::test]
async fn upgraded_saved_conversation_without_last_turn_does_not_retire_on_startup() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    studio.send("Recent work before update");
    studio.idle().await;
    let first_launch = studio.file("arguments");
    let store = crate::dosi::store::Store::open(&studio.base.join("data"));
    let mut saved = store.load();
    saved.conversations[0].last_turn = None;
    saved.conversations[0].retired = false;
    store.save(&saved);

    studio.restart("Studio");
    assert!(!studio.engine.check_fresh());
    studio.send("Right after update");
    studio.idle().await;
    let fresh = studio.file("arguments");
    let after = fresh.strip_prefix(&first_launch).unwrap();
    assert!(after.contains("--resume"));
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
async fn pending_workspace_edits_keep_the_last_change_to_each_file() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    studio.instruct("Before.");
    let mut laptop = Rig::shared(&server, user, "Laptop");

    let mut out = Output::default();
    studio
        .engine
        .write_instructions(Some("First."), &mut out)
        .unwrap();
    studio
        .engine
        .write_memory(Some("Keep this."), &mut out)
        .unwrap();
    studio.engine.write_instructions(None, &mut out).unwrap();
    studio.apply(out);
    laptop.nudge();

    let mut read = Output::default();
    assert!(!laptop.engine.read_instructions(&mut read).edited);
    assert_eq!(laptop.engine.read_memory(&mut read).text, "Keep this.");
}

#[tokio::test]
async fn after_a_fresh_start_the_others_take_the_instructions_of_the_first_computer_back() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut laptop = Rig::shared(&server, user, "Laptop");
    laptop.instruct("Be thorough.");
    let mut studio = Rig::shared(&server, user, "Studio");
    studio.send("What needs me?");
    studio.idle().await;
    laptop.nudge();

    studio.instruct("Be brief.");
    let mut lost = server.lock().unwrap();
    *lost = Server {
        devices: std::mem::take(&mut lost.devices),
        ..Server::default()
    };
    drop(lost);
    studio.nudge();
    laptop.nudge();
    let brief = SharedText {
        text: Some("Be brief.".into()),
    };
    assert_eq!(server.lock().unwrap().instructions, Some(brief));
    let mut out = Output::default();
    assert_eq!(laptop.engine.read_instructions(&mut out).text, "Be brief.");
}

#[tokio::test]
async fn a_message_that_waits_here_outlasts_many_turns_elsewhere_and_a_restart() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    studio.send("slow please");
    studio.until(running).await;
    phone.nudge();
    phone.ask("What needs me?", studio.computer("Studio"));
    let conversation = conversation(&studio.snapshot());
    let laptop = Server::device(&server);
    let long_ago = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
        - 3_600_000;
    for _ in 0..1100 {
        server.lock().unwrap().records.push((
            laptop,
            DosiRecord::Turn {
                conversation: conversation.clone(),
                turn: Uuid::now_v7().to_string(),
                open: true,
                computer: "Laptop".to_owned(),
                at: long_ago,
            },
        ));
    }
    studio.nudge();
    studio.restart("Studio");
    studio.nudge();
    studio
        .until(|rig| {
            rig.file("input").contains("What needs me?") && rig.snapshot()["state"] == "idle"
        })
        .await;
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
async fn local_soul_memory_and_skill_edits_sync_and_restart_idle_claude() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut studio = Rig::shared(&server, user, "Studio");
    let mut laptop = Rig::shared(&server, user, "Laptop");

    studio.send("First");
    studio.idle().await;
    std::fs::write(
        studio._root.path().join("home/.kodosi/dosi/SOUL.md"),
        "Speak plainly and skip adjectives.",
    )
    .unwrap();
    std::fs::write(
        studio._root.path().join("home/.kodosi/dosi/MEMORY.md"),
        "# Memory\n\nLives in Athens.",
    )
    .unwrap();
    std::fs::remove_file(studio._root.path().join("arguments")).unwrap();
    studio.send("Second");
    studio.idle().await;

    let args = studio.file("arguments");
    assert!(args.contains("Speak plainly and skip adjectives."));
    assert!(args.contains("Lives in Athens."));

    laptop.nudge();
    let mut out = Output::default();
    assert_eq!(
        laptop.engine.read_instructions(&mut out).text,
        "Speak plainly and skip adjectives."
    );
    assert_eq!(
        laptop.engine.read_memory(&mut out).text,
        "# Memory\n\nLives in Athens."
    );
    assert_eq!(
        laptop.file("home/.kodosi/dosi/MEMORY.md"),
        "# Memory\n\nLives in Athens.\n"
    );

    let custom = studio
        ._root
        .path()
        .join("home/.kodosi/dosi/skills/weekly-brief");
    std::fs::create_dir_all(&custom).unwrap();
    let header = "---\nname: weekly-brief\ndescription: Use for Friday summaries.\n---\n";
    std::fs::write(custom.join("SKILL.md"), format!("{header}Body.\n")).unwrap();
    std::fs::remove_file(studio._root.path().join("arguments")).unwrap();
    studio.send("Third");
    studio.idle().await;
    let launch = studio.file("arguments");
    assert!(
        launch.contains("skills/weekly-brief/SKILL.md")
            && launch.contains("Use for Friday summaries.")
    );

    std::fs::write(custom.join("SKILL.md"), format!("{header:<65535}€")).unwrap();
    studio.send("Fourth");
    studio.idle().await;
    assert_eq!(studio.file("arguments"), launch);

    let other_user = Uuid::now_v7();
    let mut switch_out = Output::default();
    laptop.engine.share(
        Some((other_user, Uuid::now_v7().to_string())),
        || "Laptop".to_owned(),
        &mut switch_out,
    );
    assert_eq!(
        laptop.file("home/.kodosi/dosi/MEMORY.md"),
        crate::dosi::folder::DEFAULT_MEMORY
    );
    assert_eq!(
        laptop.engine.read_memory(&mut switch_out).text,
        crate::dosi::folder::DEFAULT_MEMORY
    );
}

#[tokio::test]
async fn another_account_does_not_inherit_dosis_transcript_or_a_request_for_notes() {
    let server = Arc::new(Mutex::new(Server::default()));
    let mut rig = Rig::new();
    rig.send("Hello.");
    rig.idle().await;
    let asked = rig.file("input");
    rig.engine.transcript = Some("calls/meeting.md".to_owned());
    assert!(rig.engine.works());
    assert_eq!(rig.snapshot()["workingHere"], true);

    rig.shared = Some(Shared {
        server: Arc::clone(&server),
        user: Uuid::now_v7(),
        device: Server::device(&server),
    });
    rig.join("Studio");
    assert!(rig.engine.transcript.is_none());
    assert!(!rig.engine.works());
    assert_eq!(rig.snapshot()["workingHere"], false);
    assert_eq!(rig.file("input"), asked);
}

#[tokio::test]
async fn oversized_local_memory_file_is_preserved_notifies_dosi_and_clears_on_account_switch() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let mut rig = Rig::shared(&server, user, "Studio");
    rig.send("Hello.");
    rig.idle().await;

    let too_many_lines = (0..=crate::dosi::MAX_MEMORY_LINES)
        .map(|i| format!("- line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        rig.engine
            .write_memory(Some(&too_many_lines), &mut Output::default())
            .is_err()
    );

    let memory_path = rig.base.join("home/.kodosi/dosi/MEMORY.md");
    let oversized = format!(
        "# Memory\n\nprivate-overflow-{}\n",
        "a".repeat(crate::dosi::MAX_MEMORY_BYTES + 128)
    );
    std::fs::write(&memory_path, &oversized).unwrap();

    rig.send("Second turn");
    rig.idle().await;
    assert_eq!(std::fs::read_to_string(&memory_path).unwrap(), oversized);
    let input = rig.file("input");
    assert!(input.contains("MEMORY.md") && !input.contains("private-overflow"));

    std::fs::write(&memory_path, "# Memory\n\nPrefers concise replies.\n").unwrap();
    let mut out = Output::default();
    assert_eq!(
        rig.engine.read_memory(&mut out).text,
        "# Memory\n\nPrefers concise replies."
    );
    rig.apply(out);

    std::fs::write(&memory_path, &oversized).unwrap();
    let mut read_out = Output::default();
    drop(rig.engine.read_memory(&mut read_out));
    let mut switch_out = Output::default();
    rig.engine.share(
        Some((Uuid::now_v7(), Uuid::now_v7().to_string())),
        || "Studio".to_owned(),
        &mut switch_out,
    );
    assert_eq!(
        std::fs::read_to_string(&memory_path).unwrap(),
        crate::dosi::folder::DEFAULT_MEMORY
    );
}

#[tokio::test]
async fn restoring_the_same_account_keeps_offline_memory_edits_through_the_first_sync() {
    let server = Arc::new(Mutex::new(Server::default()));
    let mut rig = Rig::shared(&server, Uuid::now_v7(), "Studio");
    let mut out = Output::default();
    rig.engine.write_memory(Some("Before."), &mut out).unwrap();
    rig.apply(out);
    let path = rig.base.join("home/.kodosi/dosi/MEMORY.md");

    std::fs::write(&path, "Edited offline.\n").unwrap();
    (rig.engine, rig.messages) = Rig::engine(&rig.base);
    rig.engine.folder().unwrap();
    rig.join("Studio");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Edited offline.\n");
    assert_eq!(
        server
            .lock()
            .unwrap()
            .memory
            .as_ref()
            .unwrap()
            .text
            .as_deref(),
        Some("Edited offline.")
    );

    let oversized = "x".repeat(crate::dosi::MAX_MEMORY_BYTES + 1);
    std::fs::write(&path, &oversized).unwrap();
    server.lock().unwrap().memory = Some(SharedText {
        text: Some("From laptop.".to_owned()),
    });
    (rig.engine, rig.messages) = Rig::engine(&rig.base);
    rig.engine.folder().unwrap();
    rig.join("Studio");
    rig.engine.meeting_folder().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), oversized);
    assert_eq!(
        rig.engine.read_memory(&mut Output::default()).text,
        "From laptop."
    );
}

#[tokio::test]
async fn an_offline_edit_does_not_migrate_to_another_account_on_restart() {
    let server = Arc::new(Mutex::new(Server::default()));
    let mut rig = Rig::shared(&server, Uuid::now_v7(), "Studio");
    let path = rig.engine.folder().unwrap().join("MEMORY.md");
    std::fs::write(&path, "Private to the first account.\n").unwrap();
    (rig.engine, rig.messages) = Rig::engine(&rig.base);
    rig.engine.folder().unwrap();
    assert_eq!(
        rig.engine.read_memory(&mut Output::default()).text,
        crate::dosi::folder::DEFAULT_MEMORY
    );
    rig.shared.as_mut().unwrap().user = Uuid::now_v7();
    rig.join("Studio");
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        crate::dosi::folder::DEFAULT_MEMORY
    );
    assert!(server.lock().unwrap().memory.is_none());
}

#[tokio::test]
async fn startup_folder_and_meeting_folder_preserve_offline_and_oversized_soul_and_memory() {
    let mut rig = Rig::new();
    rig.send("Hello.");
    rig.idle().await;

    let soul_path = rig.base.join("home/.kodosi/dosi/SOUL.md");
    let memory_path = rig.base.join("home/.kodosi/dosi/MEMORY.md");
    let edited_soul = "Keep replies under three bullets.\n";
    let oversized_memory = format!(
        "# Memory\n\nkeep-me-{}\n",
        "x".repeat(crate::dosi::MAX_MEMORY_BYTES + 128)
    );
    std::fs::write(&soul_path, edited_soul).unwrap();
    std::fs::write(&memory_path, &oversized_memory).unwrap();

    // Simulate a fresh restart before any turn syncs local files.
    let (mut restarted, _rx) = Engine::load(
        &rig.base.join("data"),
        &rig.base.join("home"),
        Arc::new(Stub {
            program: rig.base.join("stub"),
        }),
    );
    restarted.folder().unwrap();
    assert_eq!(std::fs::read_to_string(&soul_path).unwrap(), edited_soul);
    assert_eq!(
        std::fs::read_to_string(&memory_path).unwrap(),
        oversized_memory
    );

    restarted.meeting_folder().unwrap();
    assert_eq!(std::fs::read_to_string(&soul_path).unwrap(), edited_soul);
    assert_eq!(
        std::fs::read_to_string(&memory_path).unwrap(),
        oversized_memory
    );

    let mut out = Output::default();
    assert_eq!(
        restarted.read_instructions(&mut out).text,
        edited_soul.trim()
    );
}

const COPILOT_STUB: &str = r#"#!/usr/bin/env python3
import json, os, sys

here = os.path.dirname(os.path.abspath(__file__))

def send(obj):
    b = json.dumps(obj).encode()
    sys.stdout.buffer.write(f"Content-Length: {len(b)}\r\n\r\n".encode() + b)
    sys.stdout.buffer.flush()

def recv():
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        s = line.decode().strip()
        if not s:
            if length is not None:
                break
            continue
        if s.lower().startswith("content-length:"):
            length = int(s.split(":", 1)[1].strip())
    return json.loads(sys.stdin.buffer.read(length).decode())

sid = None
while True:
    msg = recv()
    if msg is None:
        break
    with open(os.path.join(here, "copilot_log"), "a") as f:
        f.write(json.dumps(msg) + "\n")
    method = msg.get("method")
    rid = msg.get("id")
    params = msg.get("params") or {}
    if method == "session.resume":
        missing = os.path.join(here, "missing")
        if os.path.exists(missing):
            os.remove(missing)
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32603, "message": f"Session not found: {params.get('sessionId')}"}})
            continue
        sid = params.get("sessionId")
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}})
    elif method == "session.create":
        sid = params.get("sessionId") or "cp-created"
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}})
    elif method == "session.send":
        if params.get("prompt") == "ambiguous" and not os.path.exists(os.path.join(here, "accepted")):
            open(os.path.join(here, "accepted"), "w").close()
            sys.exit(1)
        send({"jsonrpc": "2.0", "id": rid, "result": {"messageId": "u1"}})
        prompt = params.get("prompt", "")
        if prompt == "fail then idle":
            for kind in ["session.error", "session.idle"]:
                send({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":sid,"event":{"type":kind,"data":{"message":"provider error"}}}})
            continue
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "assistant.message_delta", "data": {"messageId": "m1", "deltaContent": "Copilot: "}}}})
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "assistant.message", "data": {"messageId": "m1", "content": f"Copilot: {prompt}"}}}})
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "session.idle", "data": {}}}})
"#;

struct CopilotStub {
    program: PathBuf,
}

impl Runners for CopilotStub {
    fn installed(&self) -> Answer<Option<Vec<DosiAgent>>> {
        Box::pin(async {
            Some(vec![
                DosiAgent {
                    agent: Agent::Claude,
                    installed: false,
                },
                DosiAgent {
                    agent: Agent::Codex,
                    installed: false,
                },
                DosiAgent {
                    agent: Agent::Copilot,
                    installed: true,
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

impl Rig {
    fn copilot_engine(base: &Path) -> (Engine, mpsc::Receiver<Message>) {
        Engine::load(
            &base.join("data"),
            &base.join("home"),
            Arc::new(CopilotStub {
                program: base.join("copilot-stub"),
            }),
        )
    }

    fn copilot() -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = kodosi_os::fs::canonicalize(root.path()).unwrap();
        kodosi_os::process::write_program(&base.join("copilot-stub"), COPILOT_STUB).unwrap();
        let (mut engine, messages) = Self::copilot_engine(&base);
        engine
            .configure(
                &AgentChoiceChange::Tab {
                    agent: Some(Agent::Copilot),
                },
                &mut Output::default(),
            )
            .unwrap();
        Self {
            engine,
            messages,
            base,
            shared: None,
            _root: root,
        }
    }

    fn lose_copilot_session(&mut self) {
        self.engine.shutdown();
        std::fs::write(self.base.join("missing"), b"").unwrap();
        (self.engine, self.messages) = Self::copilot_engine(&self.base);
    }

    fn copilot_prompts(&self) -> Vec<String> {
        self.file("copilot_log")
            .lines()
            .filter_map(|line| {
                let command: Value = serde_json::from_str(line).unwrap();
                command
                    .pointer("/params/prompt")?
                    .as_str()
                    .map(str::to_owned)
            })
            .collect()
    }
}

#[tokio::test]
async fn copilot_server_runs_persistent_turns_and_recovers_missing_session() {
    let mut rig = Rig::copilot();
    rig.send("first turn");
    rig.idle().await;
    assert_eq!(
        texts(&rig.items()),
        [("Copilot: first turn".to_owned(), false)]
    );
    rig.send("second turn");
    rig.idle().await;
    assert_eq!(
        rig.file("copilot_log")
            .matches("\"session.create\"")
            .count(),
        1
    );
    assert_eq!(rig.copilot_prompts(), ["first turn", "second turn"]);

    rig.lose_copilot_session();
    rig.send("after missing");
    rig.idle().await;
    let log = rig.file("copilot_log");
    assert_eq!(log.matches("\"session.resume\"").count(), 1);
    assert_eq!(log.matches("\"session.create\"").count(), 2);
    let prompts = rig.copilot_prompts();
    assert_eq!(prompts.len(), 3);
    let prompt = &prompts[2];
    assert!(
        prompt.contains("The person: first turn") && prompt.contains("You: Copilot: second turn")
    );
    assert!(prompt.ends_with("after missing"));
}

#[tokio::test]
async fn a_late_idle_after_a_provider_error_cannot_end_the_queued_turn() {
    let mut rig = Rig::copilot();
    rig.send("fail then idle");
    rig.send("second turn");
    rig.idle().await;
    assert_eq!(
        texts(&rig.items()),
        [("Copilot: second turn".to_owned(), false)]
    );
    assert_eq!(rig.copilot_prompts(), ["fail then idle", "second turn"]);
}

#[tokio::test]
async fn a_late_session_after_setup_expired_cannot_send_the_failed_prompt() {
    use crate::dosi::engine::Run;
    let mut rig = Rig::copilot();
    rig.send("expired");
    rig.send("queued");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let message = tokio::time::timeout_at(deadline, rig.messages.recv())
            .await
            .unwrap()
            .unwrap();
        if let Message::Run(Run::Line { process, .. }) = &message {
            let expiry = Message::Run(Run::SetupExpired { process: *process });
            rig.engine.handle(expiry, &mut Output::default());
            rig.engine.handle(message, &mut Output::default());
            break;
        }
        rig.engine.handle(message, &mut Output::default());
    }
    rig.idle().await;
    assert_eq!(rig.copilot_prompts(), ["queued"]);
}

#[tokio::test]
async fn stopping_during_provider_recovery_releases_the_queue_once() {
    use crate::dosi::engine::Run;
    let mut rig = Rig::copilot();
    rig.send("first turn");
    rig.idle().await;
    rig.lose_copilot_session();
    rig.send("interrupted");
    rig.send("queued");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let message = tokio::time::timeout_at(deadline, rig.messages.recv())
            .await
            .unwrap()
            .unwrap();
        let missing = matches!(&message, Message::Run(Run::Line { line, .. }) if line.contains("Session not found"));
        if missing {
            rig.stop();
        }
        rig.engine.handle(message, &mut Output::default());
        if missing {
            break;
        }
    }
    rig.idle().await;
    let prompts = rig.copilot_prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].ends_with("queued"));
}

#[tokio::test]
async fn copilot_does_not_repeat_a_received_prompt_when_its_reply_is_lost() {
    let mut rig = Rig::copilot();
    rig.send("warm");
    rig.idle().await;
    rig.send("ambiguous");
    rig.idle().await;
    assert_eq!(rig.copilot_prompts(), ["warm", "ambiguous"]);
    assert!(rig.items().iter().any(|item| matches!(
        item.body,
        DosiBody::Notice {
            tone: DosiTone::Failed,
            ..
        }
    )));
    rig.send("next");
    rig.idle().await;
    assert_eq!(rig.copilot_prompts(), ["warm", "ambiguous", "next"]);
}

#[tokio::test]
async fn a_typed_request_waits_until_the_device_can_save_that_it_may_be_sent() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    let begin = phone.submit("only once", &studio, None).write.unwrap();
    phone.without_storage(|phone| {
        assert!(phone.accept(begin).write.is_none());
        assert_eq!(phone.waiting(), ["Studio"]);
    });

    let mut out = Output::default();
    phone.viewer.retry_now(&mut out);
    let request = out.write.unwrap();
    assert!(matches!(request, DosiRecord::Ask { .. }));
    phone.restart();
    assert!(phone.items().iter().any(failed));
    assert_eq!(server.lock().unwrap().records.len(), 1);
}

#[tokio::test]
async fn cancelling_a_queued_request_requires_a_saved_withdrawal() {
    let server = Arc::new(Mutex::new(Server::default()));
    let user = Uuid::now_v7();
    let studio = Rig::shared(&server, user, "Studio");
    let mut phone = Phone::new(&server, user);
    let begin = phone.submit("keep queued", &studio, None).write.unwrap();
    phone.submit("cancel this", &studio, None);
    let id = phone.items()[1].id.clone();
    phone.without_storage(|phone| {
        let mut out = Output::default();
        assert!(phone.viewer.unqueue(&id, &mut out).is_err());
        assert_eq!(phone.waiting(), ["Studio", "Studio"]);
        assert!(out.write.is_none());
    });

    phone.act(|v, out| v.unqueue(&id, out).unwrap());
    assert_eq!(phone.waiting(), ["Studio"]);
    phone.store(begin);
    phone.restart();
    assert_eq!(people(&phone.items()), ["keep queued"]);
}
