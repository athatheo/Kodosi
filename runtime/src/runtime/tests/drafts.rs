use super::*;
use crate::{
    EventBody, chat::ChatDraft, dosi::DosiLog, network::NetworkEvent, protocol::DraftPlace,
    runtime::sessions::drafts::Drafts,
};

/// An app with a box, and the folder in which the engine keeps what is in it.
struct Desk {
    runtime: Runtime,
    app: Client,
    place: DraftPlace,
    root: tempfile::TempDir,
}

impl Desk {
    fn new(place: DraftPlace) -> Self {
        let (mut runtime, root) = registry_fixture();
        sign_in(&mut runtime, true);
        let app = joined(&mut runtime, Origin::App);
        Self {
            runtime,
            app,
            place,
            root,
        }
    }

    fn tell(&mut self, command: Command) {
        let command = as_client(&self.runtime, command);
        self.runtime.command(&command, self.app.clone());
    }

    fn write(&mut self, text: &str) {
        self.tell(Command::SaveDraft {
            request_id: Uuid::now_v7().to_string(),
            place: self.place.clone(),
            draft: ChatDraft {
                text: text.to_owned(),
                ..ChatDraft::default()
            },
        });
    }

    /// What the box has after the engine and the app ended now and started again.
    async fn kept(&mut self) -> String {
        self.runtime.drafts.saved().await;
        let key = self.runtime.draft_key(&self.place).unwrap();
        let again = Drafts::load(&self.root.path().join("core"));
        again.get(&key).cloned().unwrap_or_default().text
    }
}

#[tokio::test]
async fn a_message_for_a_project_is_unsent_until_it_is_there_and_the_next_words_stand_below_it() {
    let project = Uuid::now_v7().to_string();
    for arrives in [true, false] {
        let mut desk = Desk::new(DraftPlace::Project {
            project_id: project.clone(),
        });
        desk.write("First\n");
        let id = Uuid::now_v7().to_string();
        let post = json!({"type":"project.act","requestId":id,"projectId":project,
            "action":{"type":"post","text":"First","drafted":true}});
        desk.tell(serde_json::from_value(post).unwrap());
        desk.write("");
        assert_eq!(desk.kept().await, "First");
        desk.write("Second");
        assert_eq!(desk.kept().await, "First\nSecond");
        if arrives {
            let content = json!({"projectId":project,"replacements":[],"clearedPosition":0,"lastMessagePurgeSequence":0,"tasks":[],
                "repositories":[],"sequence":1,"hasOlder":false,"historyTrimmed":false,
                "messages":[{"id":id,"position":1,"authorId":"owner","authorName":"You","agent":null,
                    "terminalId":null,"text":"First","deleted":false,"createdAt":"2026-12-26T10:00:00Z"}]});
            let content = serde_json::from_value(content).unwrap();
            let runtime = &mut desk.runtime;
            runtime.network_event(BackendEvent {
                generation: runtime.network.generation(),
                user_id: runtime.scope.user.clone(),
                event: NetworkEvent::App(EventBody::ProjectSnapshot { content }),
            });
            assert_eq!(desk.kept().await, "Second");
        }
        // Nobody answers for the server, so the command fails when its time is over.
        tokio::time::pause();
        complete_next_job(&mut desk.runtime).await;
        tokio::time::resume();
        let rest = if arrives { "Second" } else { "First\nSecond" };
        assert_eq!(desk.kept().await, rest);
        desk.write("Third");
        assert_eq!(desk.kept().await, "Third");
    }
}

#[tokio::test]
async fn a_message_for_dosi_is_unsent_until_dosi_has_it_and_the_next_words_stay() {
    let mut desk = Desk::new(DraftPlace::Dosi);
    desk.runtime.dosi.turn_on(true).unwrap();
    let send = |desk: &mut Desk| {
        let [id, studio] = [(); 2].map(|()| Uuid::now_v7().to_string());
        let send = json!({"type":"dosi.send","requestId":id,"text":"First","device":studio,"drafted":true});
        desk.tell(serde_json::from_value(send).unwrap());
    };
    desk.write("First\nSecond");
    send(&mut desk);
    assert_eq!(desk.kept().await, "First\nSecond", "Dosi did not take it");
    let runtime = &mut desk.runtime;
    runtime.share_dosi(Some((Uuid::now_v7(), "laptop".to_owned())));
    let generation = runtime.dosi_chat().generation();
    runtime.dosi.synced(generation, Ok(DosiLog::default()));
    send(&mut desk);
    assert_eq!(desk.kept().await, "Second");
}

#[tokio::test]
async fn a_box_keeps_as_much_as_a_note_hands_over_and_says_once_when_it_has_more() {
    let mut desk = Desk::new(DraftPlace::Dosi);
    let mut events = desk.runtime.clients.listen();
    let mut told = || {
        let told = heard_by(&mut events).into_iter();
        told.filter(|(_, event)| event["type"] == "session.notice")
            .count()
    };
    let whole = "字".repeat(100_000);
    desk.write(&whole);
    assert!(desk.kept().await == whole);
    assert_eq!(told(), 0);
    for more in ["a", "ab"] {
        desk.write(&format!("{whole}{more}"));
    }
    assert!(desk.kept().await == whole, "the last copy that fits stays");
    assert_eq!(told(), 1);
    desk.write("Short");
    assert_eq!(desk.kept().await, "Short");
    desk.write(&format!("{whole}a"));
    assert_eq!(told(), 1);
}
