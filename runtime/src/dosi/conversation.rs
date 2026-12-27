//! The messages of one conversation with Dosi, in the order of the log.

use std::collections::{HashSet, VecDeque};

use uuid::Uuid;

use super::{DosiBody, DosiComputer, DosiItem, DosiPage, DosiVoice};

#[cfg(feature = "host")]
mod reading;
#[cfg(feature = "host")]
mod turn;

#[cfg(feature = "host")]
pub(crate) use reading::SEARCH_LIMIT;

pub(super) const MAX_ITEMS: usize = 1000;
pub(super) const MAX_TEXT_BYTES: usize = 256 * 1024;
const WINDOW_ITEMS: usize = 60;
const WINDOW_BYTES: usize = 256 * 1024;
const PAGE_ITEMS: usize = 40;

struct Entry {
    item: DosiItem,
    sequence: Option<u64>,
    mine: bool,
    delivery: Delivery,
}

/// How far an item got. The agent reads only what was sent.
pub(super) enum Delivery {
    /// A request to a computer that did not open it yet.
    Asked(Ask),
    /// Words that came back to the person.
    Failed,
    Sent,
}

/// What belongs to a request beside its words.
pub(super) struct Ask {
    pub computer: DosiComputer,
    pub from: String,
    #[cfg_attr(
        feature = "phone",
        expect(dead_code, reason = "only a computer answers")
    )]
    pub context: Option<String>,
    pub voice: Option<DosiVoice>,
    pub state: Asked,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    Waiting,
    /// The person took it back, but the server has not said that it knows.
    Withdrawing,
    /// Nobody sees it any more.
    Withdrawn,
    /// A computer took it in an earlier run, and the log has yet to tell of the turn.
    Taken,
}

impl Ask {
    pub(super) const fn waits(&self) -> bool {
        matches!(self.state, Asked::Waiting | Asked::Withdrawing)
    }
}

impl Entry {
    const fn ask(&self) -> Option<&Ask> {
        match &self.delivery {
            Delivery::Asked(ask) => Some(ask),
            _ => None,
        }
    }

    /// The log has it at `sequence`.
    fn number(&mut self, sequence: u64) {
        self.sequence = self.sequence.max(Some(sequence));
    }
}

fn blank_reply(item: &DosiItem) -> bool {
    matches!(&item.body, DosiBody::Text { text, live: true, .. } if text.trim().is_empty())
}

pub(super) struct Conversation {
    pub id: String,
    pub started_at: i64,
    pub confirmed: bool,
    entries: VecDeque<Entry>,
    writers: VecDeque<(String, String)>,
}

pub(super) fn time_of(id: &str) -> Option<i64> {
    let (seconds, nanos) = Uuid::parse_str(id).ok()?.get_timestamp()?.to_unix();
    i64::try_from(seconds)
        .ok()?
        .checked_mul(1000)?
        .checked_add(i64::from(nanos / 1_000_000))
}

pub(super) fn clip(text: &str, bytes: usize) -> String {
    let mut result = String::with_capacity(text.len().min(bytes));
    append_clipped(&mut result, text, bytes);
    result
}

pub(super) fn append_clipped(current: &mut String, text: &str, bytes: usize) -> bool {
    if current.len() + text.len() <= bytes {
        current.push_str(text);
        return false;
    }
    let mark = if bytes >= '…'.len_utf8() { "…" } else { "" };
    let end = bytes - mark.len();
    if current.len() > end {
        current.truncate(current.floor_char_boundary(end));
    } else {
        current.push_str(&text[..text.floor_char_boundary(end - current.len())]);
    }
    current.push_str(mark);
    true
}

impl Conversation {
    pub(super) fn begun(id: String) -> Self {
        let started_at = time_of(&id).unwrap_or_else(crate::clock::now_signed_ms);
        Self {
            confirmed: true,
            ..Self::new(id, started_at)
        }
    }

    pub(super) fn new(id: String, started_at: i64) -> Self {
        Self {
            id,
            started_at,
            confirmed: false,
            entries: VecDeque::new(),
            writers: VecDeque::new(),
        }
    }

    fn shown(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        let withdrawn = |ask: &Ask| ask.state == Asked::Withdrawn;
        self.entries
            .iter()
            .filter(move |entry| !entry.ask().is_some_and(withdrawn) && !blank_reply(&entry.item))
    }

    pub(super) fn all(&self) -> impl DoubleEndedIterator<Item = &DosiItem> {
        self.shown().map(|entry| &entry.item)
    }

    pub(super) fn items(&self) -> impl DoubleEndedIterator<Item = &DosiItem> {
        self.shown()
            .filter(|entry| matches!(entry.delivery, Delivery::Sent))
            .map(|entry| &entry.item)
    }

    /// The newest item that the person sees.
    pub(super) fn last(&self) -> Option<&DosiItem> {
        self.all().next_back()
    }

    pub(super) fn open_questions(&self) -> usize {
        let open =
            |entry: &&Entry| matches!(entry.item.body, DosiBody::Question { answer: None, .. });
        self.entries.iter().filter(open).count()
    }

    /// The requests that no computer opened yet.
    pub(super) fn asks(&self) -> impl Iterator<Item = (&DosiItem, &Ask)> {
        self.entries
            .iter()
            .filter_map(|entry| Some((&entry.item, entry.ask()?)))
    }

    pub(super) fn ask_mut(&mut self, turn: &str) -> Option<(&DosiItem, &mut Ask)> {
        self.entries
            .iter_mut()
            .find_map(|entry| match &mut entry.delivery {
                Delivery::Asked(ask) if entry.item.turn == turn => Some((&entry.item, ask)),
                _ => None,
            })
    }

    pub(super) fn item(&self, id: &str) -> Option<&DosiItem> {
        self.entries
            .iter()
            .rev()
            .map(|entry| &entry.item)
            .find(|item| item.id == id)
    }

    pub(super) fn mine(&self, id: &str) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.item.id == id && entry.mine)
    }

    pub(super) fn answered(&self, id: &str) -> bool {
        self.entries.iter().any(|entry| {
            entry.item.id == id
                && matches!(
                    entry.item.body,
                    DosiBody::Question {
                        answer: Some(_),
                        ..
                    }
                )
        })
    }

    pub(super) fn clear_failure(&mut self, turn: &str) {
        self.entries
            .retain(|entry| !matches!(entry.delivery, Delivery::Failed) || entry.item.turn != turn);
    }

    pub(super) fn show_failure(&mut self, item: DosiItem, notice: DosiItem) {
        self.entries.retain(|entry| entry.item.id != item.id);
        // A message from an earlier chat stands where it came back.
        let after = if item.id < self.id {
            &notice.id
        } else {
            &item.id
        };
        let at = self
            .entries
            .iter()
            .position(|entry| entry.item.id > *after)
            .unwrap_or(self.entries.len());
        for (index, item) in [item, notice].into_iter().enumerate() {
            self.entries.insert(
                at + index,
                Entry {
                    item,
                    sequence: None,
                    mine: true,
                    delivery: Delivery::Failed,
                },
            );
        }
        self.bound();
    }

    pub(super) fn place(&mut self, item: DosiItem) {
        self.insert_local(item, Delivery::Sent);
    }

    pub(super) fn insert_local(&mut self, item: DosiItem, delivery: Delivery) {
        self.entries.push_back(Entry {
            item,
            sequence: None,
            mine: true,
            delivery,
        });
        self.bound();
    }

    pub(super) fn opened(&mut self, turn: &str, sequence: Option<u64>) {
        let mut asked = self
            .entries
            .iter_mut()
            .filter(|entry| entry.ask().is_some());
        if let Some(entry) = asked.find(|entry| entry.item.turn == turn) {
            entry.delivery = Delivery::Sent;
            // Another computer can start this turn after a provider has caught up
            // past the original request. Include it once at the opening sequence.
            entry.mine = sequence.is_none();
            entry.sequence = sequence.or(entry.sequence);
        }
    }

    pub(super) fn taken_on(&mut self, turn: &str, computer: &str) {
        if !self.writers.iter().any(|(known, _)| known == turn) {
            self.writers
                .push_back((turn.to_owned(), computer.to_owned()));
            self.writers.retain_back(MAX_ITEMS);
        }
        for entry in self
            .entries
            .iter_mut()
            .filter(|entry| entry.item.turn == turn)
        {
            entry.item.computer = Some(computer.to_owned());
        }
    }

    /// The log has an item from here.
    pub(super) fn saved(&mut self, id: &str, sequence: u64) {
        let mut entries = self.entries.iter_mut();
        if let Some(entry) = entries.find(|entry| entry.item.id == id) {
            entry.number(sequence);
        }
    }

    pub(super) fn upsert(
        &mut self,
        mut item: DosiItem,
        sequence: u64,
        mine: bool,
        restoring: bool,
        delivery: Delivery,
    ) -> bool {
        item.computer = self
            .writers
            .iter()
            .rev()
            .find(|(turn, _)| *turn == item.turn)
            .map(|(_, computer)| computer.clone());
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.item.id == item.id)
        {
            entry.number(sequence);
            if (mine && !restoring) || entry.item == item {
                return false;
            }
            entry.item = item;
            entry.mine &= mine;
            return true;
        }
        let position = self
            .entries
            .iter()
            .position(|entry| entry.sequence.is_none_or(|known| known > sequence))
            .unwrap_or(self.entries.len());
        self.entries.insert(
            position,
            Entry {
                item,
                sequence: Some(sequence),
                mine,
                delivery,
            },
        );
        self.bound();
        true
    }

    /// Forgets the oldest items, but as long as possible no request that waits.
    fn bound(&mut self) {
        while self.entries.len() > MAX_ITEMS {
            let mut entries = self.entries.iter();
            let done = entries.position(|entry| !entry.ask().is_some_and(Ask::waits));
            self.entries.remove(done.unwrap_or_default());
        }
    }

    pub(super) fn item_mut(&mut self, id: &str) -> Option<&mut DosiItem> {
        self.entries
            .iter_mut()
            .rev()
            .map(|entry| &mut entry.item)
            .find(|item| item.id == id)
    }

    pub(super) fn answer(
        &mut self,
        id: &str,
        choices: Vec<String>,
    ) -> Result<DosiItem, crate::text::Text> {
        let item = self
            .item_mut(id)
            .ok_or_else(|| text!("This question is closed."))?;
        Self::set_answer(item, choices)?;
        Ok(item.clone())
    }

    pub(super) fn propose(
        &self,
        id: &str,
        choices: Vec<String>,
    ) -> Result<DosiItem, crate::text::Text> {
        let mut item = self
            .item(id)
            .ok_or_else(|| text!("This question is closed."))?
            .clone();
        Self::set_answer(&mut item, choices)?;
        Ok(item)
    }

    fn set_answer(item: &mut DosiItem, choices: Vec<String>) -> Result<(), crate::text::Text> {
        let closed = || text!("This question is closed.");
        let DosiBody::Question {
            answer,
            options,
            multiple,
            ..
        } = &mut item.body
        else {
            return Err(closed());
        };
        if answer.is_some() {
            return Err(closed());
        }
        let own = choices
            .iter()
            .filter(|choice| !options.contains(choice))
            .count();
        let distinct = choices.iter().collect::<HashSet<_>>().len() == choices.len();
        if choices.is_empty() || own > 1 || !distinct || (!*multiple && choices.len() > 1) {
            return Err(text!(
                "Choose from the answers, and add at most one of your own."
            ));
        }
        *answer = Some(choices);
        Ok(())
    }

    pub(super) fn close(&mut self, id: &str) -> Option<DosiItem> {
        let item = self.item_mut(id)?;
        let DosiBody::Question { answer, .. } = &mut item.body else {
            return None;
        };
        if answer.is_some() {
            return None;
        }
        *answer = Some(Vec::new());
        Some(item.clone())
    }

    pub(super) fn window(&self) -> (Vec<DosiItem>, bool) {
        let page = history(self.shown().rev(), WINDOW_ITEMS);
        (page.items, page.earlier)
    }

    pub(super) fn page(&self, before: &str) -> DosiPage {
        let older = self
            .shown()
            .rev()
            .skip_while(|entry| entry.item.id != before)
            .skip(1);
        history(older, PAGE_ITEMS)
    }
}

fn history<'a>(newest_first: impl Iterator<Item = &'a Entry>, limit: usize) -> DosiPage {
    let mut items = Vec::new();
    let mut bytes = 0;
    let mut earlier = false;
    for entry in newest_first {
        let size = size(&entry.item);
        if items.len() == limit || (!items.is_empty() && bytes + size > WINDOW_BYTES) {
            earlier = true;
            break;
        }
        bytes += size;
        items.push(entry.item.clone().shown());
    }
    items.reverse();
    DosiPage { items, earlier }
}

fn size(item: &DosiItem) -> usize {
    match &item.body {
        DosiBody::Person {
            text, attachments, ..
        } => {
            text.len()
                + attachments
                    .iter()
                    .map(|file| file.name.len() + file.sha256.len())
                    .sum::<usize>()
        }
        DosiBody::Text { text, .. } | DosiBody::Reasoning { text, .. } => text.len(),
        DosiBody::Tool { text, output, .. } => {
            text.as_ref().map_or(0, String::len) + output.as_ref().map_or(0, String::len)
        }
        DosiBody::Question {
            question,
            options,
            keys,
            answer,
            ..
        } => std::iter::once(question)
            .chain(options)
            .chain(keys)
            .chain(answer.iter().flatten())
            .map(String::len)
            .sum(),
        DosiBody::Notice { text, .. } => text.as_ref().map_or(0, String::len),
    }
    .saturating_add(128)
}
