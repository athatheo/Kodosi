use std::path::Path;

use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    DosiComputer, DosiLive, DosiPage, DosiSnapshot, DosiState,
    chat::{Account, Chat, Message, Output},
};
use crate::{Error, Result, agents::AgentChoice};

pub(crate) struct Viewer {
    chat: Chat,
}

impl Viewer {
    pub(crate) fn load(data_root: &Path) -> (Self, mpsc::Receiver<Message>) {
        let (chat, receiver) = Chat::load(data_root);
        (Self { chat }, receiver)
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn sender(&self) -> mpsc::Sender<Message> {
        self.chat.sender()
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.chat.generation()
    }

    pub(crate) fn share(&mut self, account: Option<(Uuid, String)>, out: &mut Output) {
        let account = account.map(|(user, device)| Account {
            user,
            device,
            computer: String::new(),
        });
        if self.chat.differs(account.as_ref()) {
            self.chat.share(account, out);
        }
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn watched(&self) -> Option<(String, String)> {
        self.chat.watched()
    }

    #[cfg(feature = "talk")]
    pub(crate) fn conversation(&self) -> Option<String> {
        self.chat.conversation().map(|open| open.id.clone())
    }

    #[cfg(feature = "talk")]
    pub(crate) fn works_on(&self, turn: &str) -> bool {
        self.chat.works_on(turn)
    }

    #[cfg(feature = "talk")]
    pub(crate) fn awaits(&self, turn: &str) -> bool {
        self.chat.awaits(turn)
    }

    #[cfg(feature = "talk")]
    pub(crate) fn take_back_turn(&mut self, turn: &str, out: &mut Output) -> Option<String> {
        self.chat.take_back_turn(turn, out)
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn live(&mut self, live: DosiLive, out: &mut Output) -> bool {
        self.chat.live(live, out)
    }

    pub(crate) fn nudge(&mut self, sequence: Option<u64>, out: &mut Output) {
        self.chat.nudge(sequence, out);
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn retry_now(&mut self, out: &mut Output) {
        self.chat.retry_now(out);
    }

    pub(crate) fn handle(&mut self, message: Message, out: &mut Output) {
        match message {
            Message::Written { generation, result } => self.chat.written(generation, result, out),
            Message::Synced { generation, result } => {
                self.chat.synced(generation, result, out);
            }
            Message::Retry { generation } => self.chat.retry(generation, out),
            Message::Gone { generation, turn } => {
                self.chat.gone(generation, &turn, out);
            }
            #[cfg(feature = "host")]
            Message::Saved { .. }
            | Message::SavedUser { .. }
            | Message::Kept { .. }
            | Message::Run(_) => {}
        }
    }

    pub(crate) fn snapshot(&self) -> Value {
        let state = match self.chat.remote() {
            Some(remote) if remote.stopping() => DosiState::Stopping,
            Some(_) => DosiState::Working,
            None if !self.chat.ready() => DosiState::Connecting,
            None => DosiState::Idle,
        };
        let (conversation, items, earlier) = self.chat.conversation_snapshot();
        let snapshot = DosiSnapshot {
            state,
            working_here: false,
            setup: AgentChoice::default(),
            agents: Vec::new(),
            instructions_edited: false,
            user_edited: false,
            folder: String::new(),
            shared: self.chat.shared(),
            remote: self.chat.remote_snapshot(),
            conversation,
            items,
            earlier,
            queued: Vec::new(),
            asks: self.chat.waiting(),
            last: self.chat.last(),
            memory: Vec::new(),
            listen: None,
        };
        json!({"type":"dosi.snapshot","dosi":snapshot})
    }

    #[cfg(not(feature = "host"))]
    pub(crate) fn conversation_id(&self) -> Option<&str> {
        self.chat
            .conversation()
            .map(|conversation| conversation.id.as_str())
    }

    pub(crate) fn send(
        &mut self,
        text: &str,
        attachments: Vec<super::DosiAttachment>,
        context: Option<String>,
        computer: Option<DosiComputer>,
        spoken: bool,
        out: &mut Output,
    ) -> Result<()> {
        let computer = computer
            .ok_or_else(|| Error::Refused(text!("Choose one of your computers for Dosi.")))?;
        self.chat
            .ask(text.trim(), attachments, context, computer, spoken, out)
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn stop(&mut self, out: &mut Output) {
        self.chat.stop_remote(out);
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn unqueue(&mut self, id: &str, out: &mut Output) -> Result<()> {
        self.chat
            .take_back(id, out)
            .ok_or_else(|| Error::Refused(text!("You sent that message already.")))
    }

    pub(crate) fn answer(
        &mut self,
        item: &str,
        choices: Vec<String>,
        out: &mut Output,
    ) -> Result<()> {
        self.chat.answer(item, choices, out).map(drop)
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn renew(&mut self, out: &mut Output) {
        self.chat.renew(out);
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn page(&self, before: &str) -> DosiPage {
        self.chat.page(before)
    }
}
