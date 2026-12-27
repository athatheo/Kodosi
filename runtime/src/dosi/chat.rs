//! The conversation with Dosi as every device of the person has it. Inputs change it, and `take`
//! says what to tell the apps, what to write to the log and whether to read it now.

use std::{collections::BTreeSet, path::Path, time::Duration};

use tokio::time::Instant;
use uuid::Uuid;

use super::{
    DosiAsk, DosiBody, DosiComputer, DosiConversation, DosiItem, DosiLive, DosiPage, DosiRecord,
    DosiSnapshot, DosiState,
    conversation::{self, Ask, Asked, Conversation},
    live,
    shared::Shared,
    status::Work,
    store::{Book, Marks, Store},
};
use crate::{Error, Result, text::Text};

mod asks;
#[cfg(feature = "host")]
mod here;
mod replay;
mod said;
mod sync;

const REMOTE_LIFE: Duration = Duration::from_mins(10);
const REMOTE_STOP: Duration = Duration::from_secs(8);
pub(super) const MAX_WAITING: usize = 8;

#[derive(Default)]
pub(crate) struct Output {
    /// Items that are new or changed.
    pub items: Vec<DosiItem>,
    /// The apps get the whole conversation again.
    pub snapshot: bool,
    pub write: Option<DosiRecord>,
    /// The last record that is known here. The log is read from the next one on.
    pub read: Option<u64>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Account {
    pub user: Uuid,
    pub device: String,
    pub computer: String,
}

/// What another device wrote for a turn of this computer.
#[cfg_attr(
    feature = "phone",
    expect(dead_code, reason = "only a computer runs turns")
)]
pub(crate) enum Heard {
    Stopped(String),
    Answered(DosiItem),
}

/// A turn that runs on another computer.
pub(super) struct Remote {
    turn: String,
    computer: String,
    device: Option<String>,
    last: i64,
    /// The last record when the log was asked for a newer one, because the turn was silent for long.
    asked: Option<i64>,
    stopping: Option<Instant>,
    unfinished: Vec<DosiItem>,
}

impl Remote {
    /// How long the turn still counts as running if nobody hears of it again.
    fn left(&self) -> Option<Duration> {
        let silent = u64::try_from(crate::clock::now_signed_ms() - self.last).unwrap_or_default();
        let left = REMOTE_LIFE.checked_sub(Duration::from_millis(silent))?;
        let left = match self.stopping {
            Some(stopping) => left.min(REMOTE_STOP.checked_sub(stopping.elapsed())?),
            None => left,
        };
        (!left.is_zero()).then_some(left)
    }

    pub(super) const fn stopping(&self) -> bool {
        self.stopping.is_some()
    }
}

#[derive(Clone, Copy)]
struct Seen {
    sequence: u64,
    mine: bool,
    restoring: bool,
}

pub(crate) fn off() -> Text {
    text!("Dosi is off. Turn it on in Settings.")
}

pub(crate) struct Chat {
    pub(super) store: Store,
    choice: Option<bool>,
    /// What `take` tells beside what follows from the rest.
    pub(super) out: Output,
    shared: Option<Shared>,
    /// The next record of the log of a device without an account.
    next: u64,
    generation: u64,
    device: String,
    conversation: Option<Conversation>,
    remote: Option<Remote>,
    /// What this device asked in an earlier chat and nobody took, until the next chat shows it.
    unread: Vec<DosiItem>,
    last: Option<DosiComputer>,
    marks: Marks,
    devices: Option<BTreeSet<String>>,
}

impl DosiItem {
    fn canvas_origin(&mut self, device: Option<&str>) {
        if let DosiBody::Tool {
            action: crate::deeds::Deed::Show,
            target: Some(target),
            ..
        } = &mut self.body
            && let Some(canvas) = &mut target.canvas
        {
            canvas.device = device.map(str::to_owned);
        }
    }

    pub(super) fn failure(turn: &str, reason: &crate::text::Text) -> Self {
        Self {
            id: Uuid::now_v7().to_string(),
            turn: turn.to_owned(),
            at: crate::clock::now_signed_ms(),
            body: DosiBody::Notice {
                tone: super::DosiTone::Unsent,
                text: Some(conversation::clip(&reason.to_string(), 2000)),
            },
            computer: None,
        }
    }
}

impl Chat {
    pub(crate) fn load(data_root: &Path) -> Self {
        let store = Store::open(data_root);
        let mut chat = Self {
            choice: std::fs::read_to_string(store.root.join("use"))
                .ok()
                .and_then(|value| value.parse().ok()),
            store,
            out: Output::default(),
            shared: None,
            next: 1,
            generation: 0,
            device: String::new(),
            conversation: None,
            remote: None,
            unread: Vec::new(),
            last: None,
            marks: Marks::default(),
            devices: None,
        };
        chat.open(None);
        chat
    }

    /// The choice belongs to the device. Until someone makes it, follow the current account's chat.
    pub(crate) const fn is_on(&self) -> bool {
        match self.choice {
            Some(on) => on,
            None => self.conversation.is_some(),
        }
    }

    pub(crate) const fn is_chosen(&self) -> bool {
        self.choice.is_some()
    }

    pub(crate) fn turn_on(&mut self, on: bool) -> Result<()> {
        kodosi_os::fs::write_private(&self.store.root.join("use"), on.to_string().as_bytes())?;
        self.choice = Some(on);
        self.show_again();
        Ok(())
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the chat belongs to another account or device than this one.
    pub(crate) fn differs(&self, account: Option<&Account>) -> bool {
        let same = |shared: &Shared, account: &Account| {
            shared.account.user == account.user && shared.account.device == account.device
        };
        match (&self.shared, account) {
            (None, None) => false,
            (Some(shared), Some(account)) => !same(shared, account),
            _ => true,
        }
    }

    pub(crate) fn switch_account(&mut self, account: Option<Account>) {
        self.generation += 1;
        self.open(account);
    }

    fn open(&mut self, account: Option<Account>) {
        let book = account
            .as_ref()
            .map_or(Book::Local, |account| Book::Shared(account.user));
        let log = self.store.log(book);
        self.marks = account
            .as_ref()
            .map_or_else(Marks::default, |account| self.store.marks(account.user));
        self.devices = None;
        self.device = account
            .as_ref()
            .map_or_default(|account| account.device.clone());
        self.next = log.sequence + 1;
        self.shared = account.map(|account| {
            let synced = (log.sequence > 0).then_some(log.sequence);
            Shared::new(account, synced, &self.store)
        });
        self.conversation = None;
        self.remote = None;
        self.unread.clear();
        self.last = None;
        self.replay(log.entries, true);
        self.restore_requests();
        if log.reset
            && let Some(shared) = &mut self.shared
        {
            shared.reset();
            self.remote = None;
        }
        self.out = Output {
            snapshot: true,
            ..Output::default()
        };
    }

    /// A turn elsewhere that nobody heard of for long is over, unless the log knows more of it. A device that slept
    /// did not hear what the server told.
    fn forget_silent_turn(&mut self) {
        let silent = self
            .remote
            .as_mut()
            .filter(|remote| remote.left().is_none());
        let (Some(remote), Some(shared)) = (silent, &mut self.shared) else {
            return;
        };
        let asks = !remote.stopping() && remote.asked != Some(remote.last);
        if asks {
            remote.asked = Some(remote.last);
            shared.hear(None);
        } else if remote.stopping() || shared.is_read() {
            self.remote = None;
            self.out.snapshot = true;
        }
    }

    /// When time alone changes something here, or allows it.
    pub(crate) fn due(&self) -> Option<Instant> {
        let rests = self.shared.as_ref().and_then(Shared::due);
        let silent = self.remote.as_ref().and_then(Remote::left);
        let silent = silent.map(|left| Instant::now() + left);
        rests.into_iter().chain(silent).min()
    }

    /// Something beside the chat changed that its snapshot tells.
    pub(crate) const fn show_again(&mut self) {
        self.out.snapshot = true;
    }

    /// What to do now. The chat counts on it that it is done.
    pub(crate) fn take(&mut self) -> Output {
        self.forget_silent_turn();
        self.keep_marks();
        let (write, read) = (self.next_write(), self.next_read());
        Output {
            write,
            read,
            ..std::mem::take(&mut self.out)
        }
    }

    /// Saves which requests and answers are settled. Nothing may act on them before.
    pub(super) fn keep_marks(&mut self) {
        let changed = self.marks.take_change();
        let Some(shared) = self.shared.as_ref().filter(|_| changed) else {
            return;
        };
        let waiting = self
            .asks()
            .filter(|(_, ask)| ask.state == Asked::Waiting && ask.computer.device == self.device)
            .map(|(item, _)| item.turn.clone())
            .min();
        self.marks.trim(waiting.as_deref());
        self.store.set_marks(shared.account.user, &self.marks);
    }

    fn leave(&mut self) {
        if let Some(left) = self.conversation.take() {
            let mine = left.asks().filter(|(_, ask)| {
                ask.state == Asked::Waiting && ask.voice.is_none() && ask.from == self.device
            });
            self.unread.extend(mine.map(|(item, _)| item.clone()));
        }
        self.remote = None;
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
        let after = conversation::time_of(floor).unwrap_or_else(crate::clock::now_signed_ms) + 1;
        let after = u64::try_from(after).unwrap_or_default();
        Uuid::new_v7(uuid::Timestamp::from_unix(
            uuid::NoContext,
            after / 1000,
            u32::try_from(after % 1000).unwrap_or_default() * 1_000_000,
        ))
        .to_string()
    }

    pub(super) fn ready(&self) -> bool {
        self.shared
            .as_ref()
            .is_none_or(|shared| shared.synced().is_some())
    }

    pub(super) fn sync_problem(&self) -> Option<crate::text::Text> {
        self.shared.as_ref()?.problem.clone()
    }

    pub(crate) fn book_user(&self) -> Option<Uuid> {
        self.shared.as_ref().map(|shared| shared.account.user)
    }

    pub(super) fn book(&self) -> Book {
        self.book_user().map_or(Book::Local, Book::Shared)
    }

    pub(super) const fn conversation(&self) -> Option<&Conversation> {
        self.conversation.as_ref()
    }

    fn asks(&self) -> impl Iterator<Item = (&DosiItem, &Ask)> {
        self.conversation.iter().flat_map(Conversation::asks)
    }

    pub(crate) fn renew(&mut self) -> Result<()> {
        if !self.ready() {
            return Err(Error::Busy);
        }
        self.retry_now();
        self.begin();
        Ok(())
    }

    fn begin(&mut self) -> &mut Conversation {
        self.leave();
        let mut current = Conversation::begun(self.fresh_id());
        self.arrive(&mut current, true);
        self.append(DosiRecord::Begin {
            conversation: current.id.clone(),
        });
        self.out.snapshot = true;
        self.conversation.insert(current)
    }

    /// The computer on which Dosi answered last.
    pub(crate) const fn last(&self) -> Option<&DosiComputer> {
        self.last.as_ref()
    }

    pub(super) const fn remote(&self) -> Option<&Remote> {
        self.remote.as_ref()
    }

    /// Plays that nobody heard of the turn elsewhere for so long.
    #[cfg(all(test, feature = "host"))]
    pub(super) fn silent_for(&mut self, time: Duration) {
        let remote = self.remote.as_mut().expect("a turn elsewhere");
        remote.last -= i64::try_from(time.as_millis()).expect("a short time");
    }

    /// What Dosi works on at another computer.
    pub(super) fn work_elsewhere(&self) -> Work<'_> {
        self.remote().map_or_default(|remote| Work {
            turn: Some(&remote.turn),
            computer: Some(&remote.computer),
            step: remote.unfinished.last(),
        })
    }

    pub(super) fn state(&self) -> DosiState {
        match self.remote() {
            _ if !self.is_on() => DosiState::Off,
            Some(remote) if remote.stopping() => DosiState::Stopping,
            Some(_) => DosiState::Working,
            None if !self.ready() => DosiState::Connecting,
            None => DosiState::Idle,
        }
    }

    /// The person waits for Dosi on the device where they spoke last.
    pub(super) fn person_spoke(&mut self, here: bool) {
        self.marks.wait(here);
    }

    pub(super) const fn awaited(&self) -> bool {
        self.marks.awaited()
    }

    /// The person sees all that Dosi said.
    pub(crate) fn person_looks(&mut self) {
        self.marks.wait(false);
    }

    pub(crate) fn works_on(&self, turn: &str) -> bool {
        self.remote().is_some_and(|remote| remote.turn == turn)
    }

    #[cfg(feature = "phone")]
    pub(crate) fn awaits(&self, turn: &str) -> bool {
        let mut asks = self.asks();
        self.works_on(turn)
            || asks.any(|(item, ask)| item.turn == turn && ask.state == Asked::Waiting)
    }

    pub(crate) fn watched(&self) -> Option<(String, String)> {
        let remote = self.remote()?;
        let device = remote
            .device
            .as_ref()
            .filter(|device| **device != self.device)?;
        Some((device.clone(), remote.turn.clone()))
    }

    /// Takes the words that another computer writes now. Says whether they follow what is shown.
    pub(crate) fn live(&mut self, mut live: DosiLive) -> bool {
        let running = self.remote().is_some_and(|remote| remote.turn == live.turn);
        let Some(remote) = self.remote.as_mut().filter(|_| running) else {
            return true;
        };
        let records = self.conversation.as_ref();
        live.items
            .retain(|entry| records.is_none_or(|records| records.item(&entry.item.id).is_none()));
        for entry in &mut live.items {
            entry.item.computer = Some(remote.computer.clone());
            entry
                .item
                .canvas_origin(Some(remote.device.as_deref().unwrap_or_default()));
        }
        let Some((changed, removed)) = live::take(&mut remote.unfinished, live) else {
            return false;
        };
        self.out.snapshot |= removed;
        self.out.items.extend(changed);
        true
    }

    pub(crate) fn snapshot(&self) -> DosiSnapshot {
        let (conversation, items, earlier) = self.conversation_snapshot();
        DosiSnapshot {
            setup: crate::agents::AgentChoice::default(),
            agents: Vec::new(),
            instructions_edited: false,
            memory_edited: false,
            instructions_problem: None,
            memory_problem: None,
            folder: String::new(),
            shared: self.shared.is_some(),
            sync_problem: self.sync_problem(),
            conversation,
            items,
            earlier,
            queued: Vec::new(),
            asks: self
                .waiting()
                .map(|(item, ask)| DosiAsk {
                    item: item.id.clone(),
                    computer: ask.computer.clone(),
                    cancellation: (ask.state == Asked::Withdrawing)
                        .then(|| text!("Cancellation pending")),
                })
                .collect(),
            last: self.last.clone(),
        }
    }

    pub(crate) fn conversation_id(&self) -> Option<&str> {
        self.conversation()
            .map(|conversation| conversation.id.as_str())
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
            items.extend(unfinished.cloned().map(DosiItem::shown));
        }
        let started = DosiConversation {
            id: conversation.id.clone(),
            started_at: conversation.started_at,
        };
        (Some(started), items, earlier)
    }

    /// All items that the person can see, also those that no app has read yet.
    pub(crate) fn items(&self) -> Vec<&DosiItem> {
        let Some(conversation) = &self.conversation else {
            return Vec::new();
        };
        let unfinished = self
            .remote()
            .map_or_default(|remote| &remote.unfinished[..]);
        let unfinished = unfinished
            .iter()
            .filter(|item| conversation.item(&item.id).is_none());
        conversation.all().chain(unfinished).collect()
    }

    pub(crate) fn page(&self, before: &str) -> DosiPage {
        self.conversation.as_ref().map_or_else(
            || DosiPage {
                items: Vec::new(),
                earlier: false,
            },
            |conversation| conversation.page(before),
        )
    }
}
