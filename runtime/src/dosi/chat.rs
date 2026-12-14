use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    DosiAsk, DosiBody, DosiComputer, DosiConversation, DosiEntry, DosiItem, DosiLive, DosiLog,
    DosiPage, DosiRecord, DosiRemote, SharedInstructions, SharedMemory,
    conversation::{self, Conversation},
    live,
    outbox::Failed,
    shared::Shared,
    store::{Book, Marks, Store},
};
use crate::{Error, Result};

const REMOTE_LIFE: i64 = 10 * 60 * 1000;
const REMOTE_STOP: Duration = Duration::from_secs(8);
const MESSAGES: usize = 256;
const MAX_ASKS: usize = 64;
pub(super) const MAX_WAITING: usize = 8;

pub(crate) struct Failure {
    pub retry: bool,
    pub message: crate::text::Text,
}

pub(crate) enum Message {
    Written {
        generation: u64,
        result: std::result::Result<u64, Failure>,
    },
    Synced {
        generation: u64,
        result: std::result::Result<DosiLog, Failure>,
    },
    Retry {
        generation: u64,
    },
    Gone {
        generation: u64,
        turn: String,
    },
    #[cfg(feature = "host")]
    Saved {
        generation: u64,
        instructions: SharedInstructions,
        result: std::result::Result<(), Failure>,
    },
    #[cfg(feature = "host")]
    SavedMemory {
        generation: u64,
        memory: SharedMemory,
        result: std::result::Result<(), Failure>,
    },
    #[cfg(feature = "host")]
    Run(super::engine::Run),
}

#[derive(Default)]
pub(crate) struct Output {
    pub events: Vec<Value>,
    #[cfg(feature = "talk")]
    pub items: Vec<DosiItem>,
    pub snapshot: bool,
    pub write: Option<DosiRecord>,
    pub sync: Option<u64>,
    #[cfg(feature = "host")]
    pub typing: Vec<super::engine::Typing>,
    #[cfg(feature = "host")]
    pub save: Option<SharedInstructions>,
    #[cfg(feature = "host")]
    pub save_memory: Option<SharedMemory>,
    /// A file that left Dosi's folder, so that it leaves Dosi's canvas too.
    #[cfg(feature = "host")]
    pub gone: Option<std::path::PathBuf>,
}

impl Output {
    pub(super) fn item(&mut self, item: &DosiItem) {
        self.events.push(json!({"type":"dosi.item","item":item}));
        #[cfg(feature = "talk")]
        self.items.push(item.clone());
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Account {
    pub user: Uuid,
    pub device: String,
    pub computer: String,
}

#[cfg_attr(
    not(feature = "host"),
    expect(dead_code, reason = "only a computer acts on what the server tells")
)]
pub(super) struct Synced {
    pub heard: Vec<Heard>,
    pub instructions: Option<SharedInstructions>,
    pub memory: Option<SharedMemory>,
}

pub(super) enum Heard {
    RecordsLost,
    #[cfg(feature = "host")]
    Uninstructed,
    #[cfg(feature = "host")]
    Unremembered,
    ConversationReplaced,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a computer runs turns")
    )]
    Stopped(String),
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a computer asks")
    )]
    Answered(DosiItem),
}

enum Log {
    Local { next: u64 },
    Shared(Shared),
}

pub(super) struct Remote {
    turn: String,
    computer: String,
    device: Option<String>,
    last: i64,
    stopping: Option<Instant>,
    unfinished: Vec<DosiItem>,
}

impl Remote {
    fn live(&self) -> bool {
        conversation::now() - self.last < REMOTE_LIFE
            && self
                .stopping
                .is_none_or(|stopping| stopping.elapsed() < REMOTE_STOP)
    }

    pub(super) const fn stopping(&self) -> bool {
        self.stopping.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Waiting,
    Withdrawing,
    Failed,
    Taken,
    Withdrawn,
}

pub(super) struct Ask {
    pub turn: String,
    pub item: String,
    pub computer: DosiComputer,
    from: String,
    pub text: String,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a computer answers")
    )]
    pub attachments: Vec<super::DosiAttachment>,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a computer answers")
    )]
    pub context: Option<String>,
    pub spoken: bool,
    state: Asked,
}

#[derive(Clone, Copy)]
struct Seen {
    sequence: u64,
    mine: bool,
    restoring: bool,
}

pub(super) struct Chat {
    store: Store,
    messages: mpsc::Sender<Message>,
    log: Log,
    generation: u64,
    device: String,
    conversation: Option<Conversation>,
    remote: Option<Remote>,
    asks: Vec<Ask>,
    last: Option<DosiComputer>,
    marks: Marks,
    marks_unsaved: bool,
    holding: bool,
    devices: Option<BTreeSet<String>>,
}

impl DosiItem {
    pub(super) fn failure(turn: &str, reason: &crate::text::Text) -> Self {
        Self {
            id: Uuid::now_v7().to_string(),
            turn: turn.to_owned(),
            at: conversation::now(),
            body: DosiBody::Notice {
                tone: super::DosiTone::Failed,
                text: Some(conversation::clip(&reason.to_string(), 2000)),
            },
            computer: None,
        }
    }
}

impl Chat {
    pub(super) fn load(data_root: &Path) -> (Self, mpsc::Receiver<Message>) {
        let (messages, receiver) = mpsc::channel(MESSAGES);
        let mut chat = Self {
            store: Store::open(data_root),
            messages,
            log: Log::Local { next: 1 },
            generation: 0,
            device: String::new(),
            conversation: None,
            remote: None,
            asks: Vec::new(),
            last: None,
            marks: Marks::default(),
            marks_unsaved: false,
            holding: false,
            devices: None,
        };
        chat.open(None);
        (chat, receiver)
    }

    pub(super) fn sender(&self) -> mpsc::Sender<Message> {
        self.messages.clone()
    }

    pub(super) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn later(&self, delay: Duration, message: Message) {
        let messages = self.messages.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            drop(messages.send(message).await);
        });
    }

    pub(super) fn differs(&self, account: Option<&Account>) -> bool {
        match (&self.log, account) {
            (Log::Local { .. }, None) => false,
            (Log::Shared(shared), Some(account)) => {
                shared.user != account.user || self.device != account.device
            }
            _ => true,
        }
    }

    pub(super) fn share(&mut self, account: Option<Account>, out: &mut Output) {
        self.generation += 1;
        self.open(account);
        self.request_sync(out);
        out.snapshot = true;
    }

    fn open(&mut self, account: Option<Account>) {
        let book = account
            .as_ref()
            .map_or(Book::Local, |account| Book::Shared(account.user));
        let log = self.store.log(book);
        self.marks = account
            .as_ref()
            .map_or_else(Marks::default, |account| self.store.marks(account.user));
        self.marks_unsaved = false;
        self.devices = None;
        self.device = account
            .as_ref()
            .map_or_default(|account| account.device.clone());
        self.log = match account {
            Some(account) => Log::Shared(Shared::new(
                account.user,
                account.computer,
                (log.sequence > 0).then_some(log.sequence),
                self.store.outbox(account.user, &self.device),
            )),
            None => Log::Local {
                next: log.sequence + 1,
            },
        };
        self.conversation = None;
        self.remote = None;
        self.asks.clear();
        self.last = None;
        let mut out = Output::default();
        self.hold(|chat| {
            for entry in log.entries {
                chat.record(entry, true, &mut out);
            }
            chat.restore_requests(&mut out);
        });
    }

    fn restore_requests(&mut self, out: &mut Output) {
        let Log::Shared(shared) = &self.log else {
            return;
        };
        for failed in shared.outbox.failures() {
            if self.marks.below(&failed.conversation) {
                continue;
            }
            let current = self.conversation.get_or_insert_with(|| {
                Conversation::new(failed.conversation.clone(), failed.item.at)
            });
            if current.id == failed.conversation {
                current.show_failure(failed.item.clone(), failed.notice.clone());
            }
        }
        let requests = shared.outbox.requests().cloned().collect::<Vec<_>>();
        for record in requests {
            let DosiRecord::Ask {
                conversation,
                computer,
                context,
                spoken,
                item,
            } = record
            else {
                continue;
            };
            if self.marks.below(&conversation)
                || self.marks.settled(&item.turn)
                || self.marks.withdrawn(&item.turn)
                || self
                    .conversation
                    .as_ref()
                    .is_some_and(|current| current.id > conversation)
            {
                self.retract(&item.turn);
                continue;
            }
            if self
                .conversation
                .as_ref()
                .is_none_or(|current| current.id != conversation)
            {
                self.conversation = Some(Conversation::new(conversation, item.at));
                self.asks.clear();
                self.remote = None;
            }
            self.record_ask(
                (computer, self.device.clone()),
                (context, spoken),
                item,
                None,
                out,
            );
        }
    }

    fn retract(&mut self, turn: &str) {
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.retract(turn);
        }
    }

    fn hold<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        self.holding = true;
        let result = work(self);
        self.holding = false;
        self.keep_marks();
        result
    }

    fn marked(&mut self) {
        self.marks_unsaved = true;
        if !self.holding {
            self.keep_marks();
        }
    }

    fn keep_marks(&mut self) {
        if !std::mem::take(&mut self.marks_unsaved) {
            return;
        }
        let waiting = self
            .asks
            .iter()
            .filter(|ask| {
                ask.state == Asked::Waiting
                    && !self.device.is_empty()
                    && ask.computer.device == self.device
            })
            .map(|ask| ask.turn.clone())
            .min();
        self.marks.trim(waiting.as_deref());
        if let Log::Shared(shared) = &self.log {
            self.store.set_marks(shared.user, &self.marks);
        }
    }

    fn settle_turn(&mut self, turn: &str) {
        if self.marks.settle(turn) {
            self.marked();
        }
    }

    fn raise_floor(&mut self, conversation: &str) {
        if self.marks.raise(conversation) {
            if let Log::Shared(shared) = &mut self.log {
                shared.outbox.discard_before(conversation);
            }
            self.marked();
        }
    }

    fn current_device(&self, device: &str) -> bool {
        self.devices
            .as_ref()
            .is_some_and(|devices| devices.contains(device))
    }

    fn fresh_id(&self) -> String {
        let id = Uuid::now_v7().to_string();
        let Some(floor) = self.marks.floor().filter(|floor| *floor >= id.as_str()) else {
            return id;
        };
        let after = conversation::time_of(floor).unwrap_or_else(conversation::now) + 1;
        let after = u64::try_from(after).unwrap_or_default();
        Uuid::new_v7(uuid::Timestamp::from_unix(
            uuid::NoContext,
            after / 1000,
            u32::try_from(after % 1000).unwrap_or_default() * 1_000_000,
        ))
        .to_string()
    }

    pub(super) const fn ready(&self) -> bool {
        match &self.log {
            Log::Local { .. } => true,
            Log::Shared(shared) => shared.synced().is_some(),
        }
    }

    pub(super) fn sync_problem(&self) -> Option<crate::text::Text> {
        match &self.log {
            Log::Local { .. } => None,
            Log::Shared(shared) => shared.sync_problem.clone(),
        }
    }

    pub(super) const fn shared(&self) -> bool {
        matches!(self.log, Log::Shared(_))
    }

    #[cfg(feature = "host")]
    pub(super) const fn book(&self) -> Book {
        match &self.log {
            Log::Local { .. } => Book::Local,
            Log::Shared(shared) => Book::Shared(shared.user),
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn computer(&self) -> String {
        match &self.log {
            Log::Local { .. } => String::new(),
            Log::Shared(shared) => shared.computer.clone(),
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn device(&self) -> &str {
        &self.device
    }

    pub(super) const fn conversation(&self) -> Option<&Conversation> {
        self.conversation.as_ref()
    }

    #[cfg(feature = "host")]
    pub(super) const fn conversation_mut(&mut self) -> Option<&mut Conversation> {
        self.conversation.as_mut()
    }

    #[cfg(feature = "host")]
    pub(super) fn current(&mut self, out: &mut Output) -> &mut Conversation {
        if self.conversation.is_none() {
            self.renew(out);
        }
        self.conversation
            .get_or_insert_with(|| Conversation::begun(Uuid::now_v7().to_string()))
    }

    pub(super) fn renew(&mut self, out: &mut Output) {
        let id = self.fresh_id();
        self.raise_floor(&id);
        self.conversation = Some(Conversation::begun(id.clone()));
        self.remote = None;
        self.asks.clear();
        self.append(DosiRecord::Begin { conversation: id }, out);
        out.snapshot = true;
    }

    pub(super) fn remote(&self) -> Option<&Remote> {
        self.remote.as_ref().filter(|remote| remote.live())
    }

    #[cfg(feature = "talk")]
    pub(super) fn works_on(&self, turn: &str) -> bool {
        self.remote().is_some_and(|remote| remote.turn == turn)
    }

    #[cfg(feature = "talk")]
    pub(super) fn awaits(&self, turn: &str) -> bool {
        self.works_on(turn)
            || self
                .asks
                .iter()
                .any(|ask| ask.turn == turn && ask.state == Asked::Waiting)
    }

    pub(super) fn watched(&self) -> Option<(String, String)> {
        let remote = self.remote()?;
        let device = remote
            .device
            .as_ref()
            .filter(|device| **device != self.device)?;
        Some((device.clone(), remote.turn.clone()))
    }

    pub(super) fn live(&mut self, mut live: DosiLive, out: &mut Output) -> bool {
        let Some(remote) = self
            .remote
            .as_mut()
            .filter(|remote| remote.live() && remote.turn == live.turn)
        else {
            return true;
        };
        let records = self.conversation.as_ref();
        live.items
            .retain(|entry| records.is_none_or(|records| records.item(&entry.item.id).is_none()));
        for entry in &mut live.items {
            entry.item.computer = Some(remote.computer.clone());
        }
        let Some(changed) = live::take(&mut remote.unfinished, live) else {
            return false;
        };
        for item in changed {
            out.item(item);
        }
        true
    }

    pub(super) fn remote_snapshot(&self) -> Option<DosiRemote> {
        self.remote().map(|remote| DosiRemote {
            computer: remote.computer.clone(),
        })
    }

    pub(super) fn conversation_snapshot(&self) -> (Option<DosiConversation>, Vec<DosiItem>, bool) {
        let Some(conversation) = &self.conversation else {
            return (None, Vec::new(), false);
        };
        let (mut items, earlier) = conversation.window();
        if let Some(remote) = self.remote() {
            let unfinished = remote
                .unfinished
                .iter()
                .filter(|item| conversation.item(&item.id).is_none());
            items.extend(unfinished.cloned());
        }
        let started = DosiConversation {
            id: conversation.id.clone(),
            started_at: conversation.started_at,
        };
        (Some(started), items, earlier)
    }

    pub(super) fn waiting(&self) -> Vec<DosiAsk> {
        self.asks
            .iter()
            .filter(|ask| matches!(ask.state, Asked::Waiting | Asked::Withdrawing))
            .map(|ask| DosiAsk {
                item: ask.item.clone(),
                computer: ask.computer.clone(),
                cancellation: (ask.state == Asked::Withdrawing)
                    .then(|| text!("Cancellation pending")),
            })
            .collect()
    }

    pub(super) fn last(&self) -> Option<DosiComputer> {
        self.last.clone()
    }

    #[cfg(feature = "host")]
    pub(super) fn asked_here(&self) -> Option<&Ask> {
        self.asks.iter().find(|ask| {
            ask.state == Asked::Waiting
                && !self.device.is_empty()
                && ask.computer.device == self.device
                && self.current_device(&ask.from)
        })
    }

    #[cfg(feature = "host")]
    pub(super) fn take(&mut self, turn: &str) {
        self.settle_turn(turn);
        if let Some(ask) = self.asks.iter_mut().find(|ask| ask.turn == turn) {
            ask.state = Asked::Taken;
        }
    }

    fn opened(&mut self, turn: &str) {
        self.settle_turn(turn);
        let Some(ask) = self.asks.iter_mut().find(|ask| ask.turn == turn) else {
            return;
        };
        if ask.state == Asked::Withdrawn
            && let Some(conversation) = self.conversation.as_mut()
        {
            conversation.reveal(turn);
        }
        ask.state = Asked::Taken;
    }

    pub(super) fn ask(
        &mut self,
        text: &str,
        attachments: Vec<super::DosiAttachment>,
        context: Option<String>,
        computer: DosiComputer,
        spoken: bool,
        out: &mut Output,
    ) -> Result<()> {
        if !self.shared() {
            return Err(Error::Refused(text!(
                "Sign in on this device to talk with Dosi on your computers."
            )));
        }
        if computer.device.is_empty() || computer.device == self.device {
            return Err(Error::Refused(text!(
                "Choose one of your computers for Dosi."
            )));
        }
        if !self.ready() || self.waiting().len() >= MAX_WAITING {
            return Err(Error::Busy);
        }
        let id = self
            .conversation
            .as_ref()
            .map_or_else(|| self.fresh_id(), |current| current.id.clone());
        let item = DosiItem {
            id: Uuid::now_v7().to_string(),
            turn: Uuid::now_v7().to_string(),
            at: conversation::now(),
            body: DosiBody::Person {
                text: text.to_owned(),
                attachments,
            },
            computer: None,
        };
        let request = DosiRecord::Ask {
            conversation: id.clone(),
            computer: computer.clone(),
            context: context.clone(),
            spoken,
            item: item.clone(),
        };
        let Log::Shared(shared) = &mut self.log else {
            return Err(Error::Stale);
        };
        let write = if self.conversation.is_none() {
            let write = shared.begin_with(id.clone(), request)?;
            self.raise_floor(&id);
            self.conversation = Some(Conversation::begun(id));
            write
        } else {
            shared.push(request)?
        };
        if write.is_some() {
            out.write = write;
        }
        self.record_ask(
            (computer, self.device.clone()),
            (context, spoken),
            item,
            None,
            out,
        );
        Ok(())
    }

    pub(super) fn take_back(&mut self, item: &str, out: &mut Output) -> Result<()> {
        let Some(turn) = self
            .asks
            .iter()
            .find(|ask| ask.item == item && ask.state == Asked::Waiting)
            .map(|ask| ask.turn.clone())
        else {
            return Ok(());
        };
        self.take_back_turn(&turn, out)?;
        Ok(())
    }

    pub(super) fn take_back_turn(
        &mut self,
        turn: &str,
        out: &mut Output,
    ) -> Result<Option<String>> {
        let Some(ask) = self
            .asks
            .iter_mut()
            .find(|ask| ask.turn == turn && ask.state == Asked::Waiting)
        else {
            return Ok(None);
        };
        let text = ask.text.clone();
        if let Log::Shared(shared) = &mut self.log
            && shared.outbox.cancel(turn)?
        {
            ask.state = Asked::Withdrawing;
            out.snapshot = true;
            let write = shared.outbox.next();
            self.send_or_retry(write, out);
        } else {
            self.hold(|chat| {
                chat.withdrawn(turn, out);
                chat.settle_turn(turn);
            });
        }
        Ok(Some(text))
    }

    pub(super) fn answer(
        &mut self,
        item: &str,
        choices: Vec<String>,
        out: &mut Output,
    ) -> Result<(DosiItem, bool)> {
        let conversation = self
            .conversation
            .as_mut()
            .ok_or_else(|| Error::Refused(text!("Dosi has no conversation.")))?;
        let here = conversation.mine(item);
        let answered = conversation.answer(item, choices).map_err(Error::Text)?;
        out.item(&answered);
        self.write(answered.clone(), out);
        Ok((answered, here))
    }

    #[cfg(feature = "host")]
    pub(super) fn close_own_questions(&mut self, out: &mut Output) {
        let Some(conversation) = self.conversation.as_mut() else {
            return;
        };
        for item in conversation.close_questions(true) {
            out.item(&item);
            self.write(item, out);
        }
    }

    pub(super) fn stop_remote(&mut self, out: &mut Output) -> bool {
        let Some(remote) = self
            .remote
            .as_mut()
            .filter(|remote| remote.live() && remote.stopping.is_none())
        else {
            return false;
        };
        remote.stopping = Some(Instant::now());
        let turn = remote.turn.clone();
        self.append(DosiRecord::Stop { turn: turn.clone() }, out);
        self.later(
            REMOTE_STOP,
            Message::Gone {
                generation: self.generation,
                turn,
            },
        );
        out.snapshot = true;
        true
    }

    pub(super) fn page(&self, before: &str) -> DosiPage {
        self.conversation.as_ref().map_or_else(
            || DosiPage {
                items: Vec::new(),
                earlier: false,
            },
            |conversation| conversation.page(before),
        )
    }

    pub(super) fn write(&mut self, item: DosiItem, out: &mut Output) {
        let Some(conversation) = &self.conversation else {
            return;
        };
        let record = DosiRecord::Item {
            conversation: conversation.id.clone(),
            item: DosiItem {
                computer: None,
                ..item
            },
        };
        self.append(record, out);
    }

    pub(super) fn append(&mut self, record: DosiRecord, out: &mut Output) {
        match &mut self.log {
            Log::Local { next } => {
                let entry = DosiEntry {
                    sequence: *next,
                    mine: true,
                    device: String::new(),
                    record,
                };
                *next += 1;
                self.store.append(Book::Local, std::slice::from_ref(&entry));
                self.settle(entry);
            }
            Log::Shared(shared) => match shared.push(record) {
                Ok(Some(record)) => out.write = Some(record),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "Dosi could not queue a conversation update"),
            },
        }
    }

    fn settle(&mut self, entry: DosiEntry) {
        match entry.record {
            DosiRecord::Item { conversation, item }
            | DosiRecord::Ask {
                conversation, item, ..
            } => {
                if let Some(current) = self
                    .conversation
                    .as_mut()
                    .filter(|current| current.id == conversation)
                {
                    current.upsert(item, entry.sequence, true, false);
                }
            }
            DosiRecord::Turn {
                open: true,
                computer,
                ..
            } => {
                if !self.device.is_empty() {
                    self.last = Some(DosiComputer {
                        device: self.device.clone(),
                        name: computer,
                    });
                }
            }
            DosiRecord::Begin { .. } | DosiRecord::Turn { .. } | DosiRecord::Stop { .. } => {}
        }
    }

    pub(super) fn request_sync(&mut self, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log
            && let Some(after) = shared.sync()
        {
            out.sync = Some(after);
        }
    }

    pub(super) fn nudge(&mut self, sequence: Option<u64>, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log
            && let Some(after) = shared.hear(sequence)
        {
            out.sync = Some(after);
        }
    }

    fn retry_later(&mut self) {
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let delay = shared.backoff();
        self.later(
            delay,
            Message::Retry {
                generation: self.generation,
            },
        );
    }

    fn send_or_retry(&mut self, record: Option<DosiRecord>, out: &mut Output) {
        if let Some(record) = record {
            out.write = Some(record);
        } else if matches!(&self.log, Log::Shared(shared) if shared.outbox.retrying()) {
            self.retry_later();
        }
    }

    pub(super) fn retry_now(&mut self, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            shared.hurry();
        }
        self.retry(self.generation, out);
    }

    pub(super) fn retry(&mut self, generation: u64, out: &mut Output) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let again = shared.retry();
        self.send_or_retry(again.write, out);
        if again.sync.is_some() {
            out.sync = again.sync;
        }
        #[cfg(feature = "host")]
        if again.save.is_some() {
            out.save = again.save;
        }
        #[cfg(feature = "host")]
        if again.save_memory.is_some() {
            out.save_memory = again.save_memory;
        }
    }

    pub(super) fn written(
        &mut self,
        generation: u64,
        result: std::result::Result<u64, Failure>,
        out: &mut Output,
    ) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        match result {
            Ok(sequence) => {
                let written = shared.written(sequence);
                let book = Book::Shared(shared.user);
                self.send_or_retry(written.write, out);
                if written.sync.is_some() {
                    out.sync = written.sync;
                }
                if let Some(DosiRecord::Stop { turn }) = &written.record {
                    self.settle_turn(turn);
                    self.withdrawn(turn, out);
                }
                if let Some(record) = written.record.filter(|_| written.follows) {
                    let entry = DosiEntry {
                        sequence,
                        mine: true,
                        device: self.device.clone(),
                        record,
                    };
                    self.store.append(book, std::slice::from_ref(&entry));
                    self.settle(entry);
                }
            }
            Err(failure) => {
                match shared.outbox.rejected(failure.retry) {
                    Some(DosiRecord::Ask { item, .. }) => {
                        self.fail_requests(&[item.turn], failure.message, out);
                    }
                    Some(DosiRecord::Item { conversation, item })
                        if matches!(item.body, DosiBody::Text { .. })
                            && let Some(current) = self
                                .conversation
                                .as_mut()
                                .filter(|current| current.id == conversation) =>
                    {
                        let notice = DosiItem::failure(&item.turn, &failure.message);
                        current.place(notice.clone());
                        out.item(&notice);
                        self.write(notice, out);
                    }
                    Some(DosiRecord::Stop { turn }) => {
                        if let Some(ask) = self
                            .asks
                            .iter_mut()
                            .find(|ask| ask.turn == turn && ask.state == Asked::Withdrawing)
                        {
                            ask.state = Asked::Waiting;
                            out.snapshot = true;
                        }
                    }
                    _ => {}
                }
                if let Log::Shared(shared) = &mut self.log {
                    let write = (!shared.outbox.retrying())
                        .then(|| shared.outbox.next())
                        .flatten();
                    self.send_or_retry(write, out);
                }
            }
        }
    }

    fn fail_requests(&mut self, turns: &[String], reason: crate::text::Text, out: &mut Output) {
        let mut failures = Vec::new();
        for turn in turns {
            let Some(ask) = self
                .asks
                .iter_mut()
                .find(|ask| ask.turn == *turn && ask.state == Asked::Waiting)
            else {
                continue;
            };
            ask.state = Asked::Failed;
            let Some(conversation) = self.conversation.as_mut() else {
                continue;
            };
            let notice = DosiItem::failure(turn, &reason);
            if let Some(item) = conversation.item(&ask.item).cloned() {
                if !ask.spoken {
                    failures.push(Failed {
                        conversation: conversation.id.clone(),
                        item: item.clone(),
                        notice: notice.clone(),
                    });
                }
                conversation.show_failure(item, notice.clone());
            } else {
                conversation.place(notice.clone());
            }
            out.item(&notice);
            out.snapshot = true;
        }
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.fail(turns, failures);
        }
    }

    pub(super) fn synced(
        &mut self,
        generation: u64,
        result: std::result::Result<DosiLog, Failure>,
        out: &mut Output,
    ) -> Option<Synced> {
        if generation != self.generation {
            return None;
        }
        let Log::Shared(shared) = &mut self.log else {
            return None;
        };
        let log = match result {
            Ok(log) => log,
            Err(failure) => {
                tracing::debug!(
                    message = %failure.message,
                    "Dosi's conversation waits for the server"
                );
                out.snapshot |= shared.sync_failed(failure.message);
                self.retry_later();
                return None;
            }
        };
        let book = Book::Shared(shared.user);
        if log.reset {
            shared.reset();
            self.store.clear(book);
            self.conversation = None;
            self.remote = None;
            self.asks.clear();
            self.restore_requests(out);
            out.snapshot = true;
            self.request_sync(out);
            return Some(Synced {
                heard: vec![Heard::RecordsLost],
                instructions: None,
                memory: None,
            });
        }
        let restoring = shared.synced().is_none();
        let known = shared.synced().unwrap_or_default();
        let again = shared.synced_to(log.sequence);
        #[cfg(feature = "host")]
        let offers = shared.offers();
        #[cfg(feature = "host")]
        let uninstructed = offers && log.instructions.is_none() && !shared.saving();
        #[cfg(feature = "host")]
        let unremembered = offers && log.memory.is_none() && !shared.saving_memory();
        #[cfg(feature = "host")]
        let instructions = log.instructions.filter(|_| !shared.saving());
        #[cfg(not(feature = "host"))]
        let instructions = None;
        #[cfg(feature = "host")]
        let memory = log.memory.filter(|_| !shared.saving_memory());
        #[cfg(not(feature = "host"))]
        let memory = None;
        self.devices = Some(log.devices).filter(|devices| devices.contains(&self.device));
        if self
            .last
            .as_ref()
            .is_some_and(|last| !self.current_device(&last.device))
        {
            self.last = None;
        }
        let entries = log
            .entries
            .into_iter()
            .filter(|entry| {
                entry.sequence > known
                    && (entry.mine
                        || self.current_device(&entry.device)
                        || !matches!(
                            entry.record,
                            DosiRecord::Ask { .. } | DosiRecord::Item { .. }
                        ))
            })
            .collect::<Vec<_>>();
        self.store.append(book, &entries);
        let heard = self.hold(|chat| {
            let mut heard = Vec::new();
            #[cfg(feature = "host")]
            if uninstructed {
                heard.push(Heard::Uninstructed);
            }
            #[cfg(feature = "host")]
            if unremembered {
                heard.push(Heard::Unremembered);
            }
            for entry in entries {
                heard.extend(chat.record(entry, restoring, out));
            }
            heard
        });
        self.drop_strangers(out);
        if let Log::Shared(shared) = &mut self.log
            && shared.outbox.recovering()
        {
            let begin = self
                .conversation
                .as_ref()
                .filter(|current| !current.confirmed)
                .map(|current| current.id.clone());
            if let Some(turn) = shared.outbox.recovered(begin) {
                self.fail_requests(
                    &[turn],
                    text!("Dosi could not confirm delivery. Check before sending again."),
                    out,
                );
            }
            if let Log::Shared(shared) = &mut self.log {
                let write = shared.outbox.next();
                self.send_or_retry(write, out);
            }
        }
        if again {
            self.request_sync(out);
        }
        out.snapshot = true;
        Some(Synced {
            heard,
            instructions,
            memory,
        })
    }

    #[cfg(feature = "host")]
    pub(super) fn save(&mut self, instructions: SharedInstructions) -> Option<SharedInstructions> {
        match &mut self.log {
            Log::Shared(shared) => shared.save(instructions),
            Log::Local { .. } => None,
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn saved(
        &mut self,
        generation: u64,
        instructions: SharedInstructions,
        result: std::result::Result<(), Failure>,
        out: &mut Output,
    ) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        match result {
            Ok(()) => out.save = shared.saved(None),
            Err(failure) if failure.retry => {
                shared.saved(Some(instructions));
                self.retry_later();
            }
            Err(failure) => {
                tracing::warn!(
                    message = %failure.message,
                    "Dosi's instructions were not shared"
                );
                out.save = shared.saved(None);
            }
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn save_memory(&mut self, memory: SharedMemory) -> Option<SharedMemory> {
        match &mut self.log {
            Log::Shared(shared) => shared.save_memory(memory),
            Log::Local { .. } => None,
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn saved_memory(
        &mut self,
        generation: u64,
        memory: SharedMemory,
        result: std::result::Result<(), Failure>,
        out: &mut Output,
    ) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        match result {
            Ok(()) => out.save_memory = shared.saved_memory(None),
            Err(failure) if failure.retry => {
                shared.saved_memory(Some(memory));
                self.retry_later();
            }
            Err(failure) => {
                tracing::warn!(message = %failure.message, "Dosi's memory was not shared");
                out.save_memory = shared.saved_memory(None);
            }
        }
    }

    pub(super) fn gone(&mut self, generation: u64, turn: &str, out: &mut Output) -> bool {
        if generation != self.generation
            || !self
                .remote
                .as_ref()
                .is_some_and(|remote| remote.turn == turn && !remote.live())
        {
            return false;
        }
        self.remote = None;
        out.snapshot = true;
        true
    }

    fn drop_strangers(&mut self, out: &mut Output) {
        let Some(devices) = &self.devices else {
            return;
        };
        let Log::Shared(shared) = &self.log else {
            return;
        };
        let removed = shared
            .outbox
            .requests()
            .filter_map(|record| match record {
                DosiRecord::Ask { computer, item, .. } if !devices.contains(&computer.device) => {
                    Some(item.turn.clone())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let strangers = self
            .asks
            .iter()
            .filter(|ask| {
                ask.state == Asked::Waiting
                    && ask.computer.device == self.device
                    && !devices.contains(&ask.from)
            })
            .map(|ask| ask.turn.clone())
            .collect::<Vec<_>>();
        if !removed.is_empty() {
            self.fail_requests(
                &removed,
                text!("Choose one of your computers for Dosi."),
                out,
            );
        }
        for turn in strangers {
            self.withdrawn(&turn, out);
            self.settle_turn(&turn);
            self.append(DosiRecord::Stop { turn }, out);
        }
    }

    fn record(&mut self, entry: DosiEntry, restoring: bool, out: &mut Output) -> Vec<Heard> {
        let seen = Seen {
            sequence: entry.sequence,
            mine: entry.mine,
            restoring,
        };
        let mut heard = Vec::new();
        match entry.record {
            DosiRecord::Begin { conversation } => {
                let newer = self
                    .conversation
                    .as_ref()
                    .is_none_or(|current| current.id < conversation);
                if newer && !self.marks.below(&conversation) {
                    self.adopt(conversation.clone(), out, &mut heard);
                }
                if let Some(current) = self
                    .conversation
                    .as_mut()
                    .filter(|current| current.id == conversation)
                {
                    current.confirmed = true;
                }
            }
            DosiRecord::Turn {
                conversation,
                turn,
                open,
                computer,
                at,
            } => {
                if self.belongs(&conversation, out, &mut heard) {
                    let writer = DosiComputer {
                        device: entry.device,
                        name: computer,
                    };
                    self.record_turn(turn, open, writer, at, seen, out);
                }
            }
            DosiRecord::Stop { turn } => {
                if let Log::Shared(shared) = &mut self.log {
                    shared.outbox.stopped(&turn);
                }
                self.settle_turn(&turn);
                if !self.withdrawn(&turn, out) && !seen.mine {
                    heard.push(Heard::Stopped(turn));
                }
            }
            DosiRecord::Item { conversation, item } => {
                if self.belongs(&conversation, out, &mut heard)
                    && let Some(answered) = self.record_item(item, seen, &entry.device, out)
                {
                    heard.push(Heard::Answered(answered));
                }
            }
            DosiRecord::Ask {
                conversation,
                computer,
                context,
                spoken,
                item,
            } => {
                if seen.mine
                    && let Log::Shared(shared) = &mut self.log
                    && shared.outbox.confirmed(&item.turn)
                {
                    self.asks
                        .retain(|ask| ask.turn != item.turn || ask.state != Asked::Failed);
                    if let Some(current) = &mut self.conversation {
                        current.clear_failure(&item.turn);
                    }
                }
                if self.belongs(&conversation, out, &mut heard) {
                    let from = entry.device;
                    self.record_ask((computer, from), (context, spoken), item, Some(seen), out);
                }
            }
        }
        heard
    }

    fn record_turn(
        &mut self,
        turn: String,
        open: bool,
        writer: DosiComputer,
        at: i64,
        seen: Seen,
        out: &mut Output,
    ) {
        if open {
            self.opened(&turn);
            if !writer.device.is_empty()
                && (self.devices.is_none() || self.current_device(&writer.device))
            {
                self.last = Some(writer.clone());
            }
        }
        if seen.mine {
            return;
        }
        if let Some(conversation) = self.conversation.as_mut() {
            conversation.taken_on(&turn, &writer.name);
        }
        if open {
            let device = Some(writer.device).filter(|device| self.current_device(device));
            self.remote_turn(turn, writer.name, device, at, out);
        } else if self
            .remote
            .as_ref()
            .is_some_and(|remote| remote.turn == turn)
        {
            self.remote = None;
            out.snapshot = true;
        }
    }

    fn withdrawn(&mut self, turn: &str, out: &mut Output) -> bool {
        let Some(ask) = self.asks.iter_mut().find(|ask| {
            ask.turn == turn && matches!(ask.state, Asked::Waiting | Asked::Withdrawing)
        }) else {
            return false;
        };
        ask.state = Asked::Withdrawn;
        if let Some(conversation) = self.conversation.as_mut() {
            conversation.withdraw(turn);
        }
        if self.marks.withdraw(turn) {
            self.marked();
        }
        out.snapshot = true;
        true
    }

    fn record_item(
        &mut self,
        item: DosiItem,
        seen: Seen,
        writer: &str,
        out: &mut Output,
    ) -> Option<DosiItem> {
        if let Some(remote) = self
            .remote
            .as_mut()
            .filter(|remote| remote.turn == item.turn)
        {
            remote.last = remote.last.max(item.at);
        }
        if let Some(remote) = self.remote.as_mut() {
            remote.unfinished.retain(|known| known.id != item.id);
        }
        let trusted = self.current_device(writer) && !self.marks.answered(&item.id);
        let current = self.conversation.as_mut()?;
        if current.answered(&item.id) {
            return None;
        }
        if !seen.restoring && !seen.mine && current.mine(&item.id) {
            let DosiBody::Question {
                answer: Some(choices),
                ..
            } = item.body
            else {
                return None;
            };
            if !trusted {
                return None;
            }
            if choices.is_empty() {
                if let Some(closed) = current.close(&item.id) {
                    out.item(&closed);
                }
                return None;
            }
            let answered = current.answer(&item.id, choices).ok()?;
            out.item(&answered);
            if self.marks.answer(&answered.id) {
                self.marked();
            }
            return Some(answered);
        }
        self.upsert(item, seen, out);
        None
    }

    fn record_ask(
        &mut self,
        (computer, from): (DosiComputer, String),
        (context, spoken): (Option<String>, bool),
        item: DosiItem,
        seen: Option<Seen>,
        out: &mut Output,
    ) {
        let DosiBody::Person { text, attachments } = &item.body else {
            return;
        };
        if !self.asks.iter().any(|ask| ask.turn == item.turn) {
            let state = if self.marks.withdrawn(&item.turn) {
                if let Some(conversation) = self.conversation.as_mut() {
                    conversation.withdraw(&item.turn);
                }
                Asked::Withdrawn
            } else if self.marks.settled(&item.turn) {
                Asked::Taken
            } else if matches!(&self.log, Log::Shared(shared) if shared.outbox.stopping(&item.turn))
            {
                Asked::Withdrawing
            } else {
                Asked::Waiting
            };
            self.asks.push(Ask {
                turn: item.turn.clone(),
                item: item.id.clone(),
                computer,
                from,
                text: text.clone(),
                attachments: attachments.clone(),
                context,
                spoken,
                state,
            });
            self.bound_asks();
            out.snapshot = true;
        }
        if let Some(seen) = seen {
            self.upsert(item, seen, out);
        } else if let Some(current) = self.conversation.as_mut() {
            current.place(item.clone());
            out.item(&item);
        }
    }

    fn upsert(&mut self, item: DosiItem, seen: Seen, out: &mut Output) {
        let Some(current) = self.conversation.as_mut() else {
            return;
        };
        // A restore publishes one snapshot. Only subsequent changes need
        // individual events for the live conversation.
        let id = (!seen.restoring).then(|| item.id.clone());
        if current.upsert(item, seen.sequence, seen.mine, seen.restoring)
            && let Some(item) = id.and_then(|id| current.item(&id))
        {
            out.item(item);
        }
    }

    fn belongs(&mut self, conversation: &str, out: &mut Output, heard: &mut Vec<Heard>) -> bool {
        match &self.conversation {
            Some(current) if current.id == conversation => true,
            Some(current) if current.confirmed || current.id.as_str() > conversation => false,
            _ if self.marks.below(conversation) => false,
            _ => {
                self.adopt(conversation.to_owned(), out, heard);
                true
            }
        }
    }

    fn adopt(&mut self, id: String, out: &mut Output, heard: &mut Vec<Heard>) {
        self.raise_floor(&id);
        heard.push(Heard::ConversationReplaced);
        self.remote = None;
        self.asks.clear();
        let started = conversation::time_of(&id).unwrap_or_else(conversation::now);
        self.conversation = Some(Conversation::new(id, started));
        out.snapshot = true;
    }

    fn remote_turn(
        &mut self,
        turn: String,
        computer: String,
        device: Option<String>,
        at: i64,
        out: &mut Output,
    ) {
        match self.remote.as_mut().filter(|remote| remote.turn == turn) {
            Some(remote) => remote.last = remote.last.max(at),
            None => {
                self.remote = Some(Remote {
                    turn: turn.clone(),
                    computer,
                    device,
                    last: at,
                    stopping: None,
                    unfinished: Vec::new(),
                });
            }
        }
        let left = self
            .remote
            .as_ref()
            .filter(|remote| remote.live())
            .map(|remote| REMOTE_LIFE - (conversation::now() - remote.last));
        match left {
            Some(left) => {
                let wait = Duration::from_millis(u64::try_from(left).unwrap_or_default())
                    + Duration::from_secs(1);
                self.later(
                    wait,
                    Message::Gone {
                        generation: self.generation,
                        turn,
                    },
                );
            }
            None => self.remote = None,
        }
        out.snapshot = true;
    }

    fn bound_asks(&mut self) {
        while self.asks.len() > MAX_ASKS {
            let done = self
                .asks
                .iter()
                .position(|ask| !matches!(ask.state, Asked::Waiting | Asked::Withdrawing))
                .unwrap_or(0);
            self.asks.remove(done);
        }
    }
}
