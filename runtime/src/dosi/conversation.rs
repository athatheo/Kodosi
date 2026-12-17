use std::collections::{HashSet, VecDeque};
#[cfg(feature = "host")]
use std::{borrow::Cow, collections::HashMap, time::Instant};

use uuid::Uuid;

use super::{DosiBody, DosiItem, DosiPage};
#[cfg(feature = "host")]
use super::{
    DosiTone, DosiToolStatus, DosiVoice,
    adapters::Event,
    expression::Cues,
    receipt::{self, Shown},
};

pub(super) const MAX_ITEMS: usize = 1000;
pub(super) const MAX_TEXT_BYTES: usize = 256 * 1024;
#[cfg(feature = "host")]
const MAX_OUTPUT_BYTES: usize = 4 * 1024;
const WINDOW_ITEMS: usize = 60;
const WINDOW_BYTES: usize = 256 * 1024;
const PAGE_ITEMS: usize = 40;
#[cfg(feature = "host")]
pub(crate) const SEARCH_LIMIT: usize = 8;
#[cfg(feature = "host")]
const FOUND_BYTES: usize = 600;
#[cfg(feature = "host")]
const NEIGHBORS: usize = 2;
#[cfg(feature = "host")]
const READ_MESSAGE_BYTES: usize = 3 * 1024;

struct Entry {
    item: DosiItem,
    sequence: Option<u64>,
    mine: bool,
    unsent: bool,
}

fn blank_reply(item: &DosiItem) -> bool {
    matches!(&item.body, DosiBody::Text { text, live: true, .. } if text.trim().is_empty())
}

#[cfg(feature = "host")]
struct Block {
    item: String,
    clipped: bool,
    began: Option<Instant>,
    cues: Cues,
}

pub(super) struct Conversation {
    pub id: String,
    pub started_at: i64,
    pub confirmed: bool,
    entries: VecDeque<Entry>,
    withdrawn: HashSet<String>,
    writers: VecDeque<(String, String)>,
    #[cfg(feature = "host")]
    turn: Option<String>,
    #[cfg(feature = "host")]
    voice: Option<DosiVoice>,
    #[cfg(feature = "host")]
    blocks: HashMap<String, Block>,
    #[cfg(feature = "host")]
    tools: HashMap<String, String>,
    #[cfg(feature = "host")]
    hidden: HashSet<String>,
}

pub(super) fn now() -> i64 {
    i64::try_from(crate::identity::now_ms()).unwrap_or(i64::MAX)
}

pub(super) fn time_of(id: &str) -> Option<i64> {
    let (seconds, nanos) = Uuid::parse_str(id).ok()?.get_timestamp()?.to_unix();
    i64::try_from(seconds)
        .ok()?
        .checked_mul(1000)?
        .checked_add(i64::from(nanos / 1_000_000))
}

#[cfg(feature = "host")]
fn around(text: &str, at: usize) -> String {
    let start = text.floor_char_boundary(at.saturating_sub(FOUND_BYTES / 3));
    let end = text.floor_char_boundary((start + FOUND_BYTES).min(text.len()));
    let part = text[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{}{part}{}",
        if start > 0 { "…" } else { "" },
        if end < text.len() { "…" } else { "" }
    )
}

#[cfg(feature = "host")]
fn original_byte(text: &str, lowercase_byte: usize) -> usize {
    let mut end = 0;
    for (at, ch) in text.char_indices() {
        end += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
        if end > lowercase_byte {
            return at;
        }
    }
    text.len()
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

#[cfg(feature = "host")]
pub(super) enum Applied {
    Live(String),
    Item(DosiItem),
}

impl Conversation {
    pub(super) fn begun(id: String) -> Self {
        let started_at = time_of(&id).unwrap_or_else(now);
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
            withdrawn: HashSet::new(),
            writers: VecDeque::new(),
            #[cfg(feature = "host")]
            turn: None,
            #[cfg(feature = "host")]
            voice: None,
            #[cfg(feature = "host")]
            blocks: HashMap::new(),
            #[cfg(feature = "host")]
            tools: HashMap::new(),
            #[cfg(feature = "host")]
            hidden: HashSet::new(),
        }
    }

    fn shown(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|entry| !self.withdrawn.contains(&entry.item.turn) && !blank_reply(&entry.item))
    }

    #[cfg(feature = "host")]
    pub(super) fn items(&self) -> impl DoubleEndedIterator<Item = &DosiItem> {
        self.shown()
            .filter(|entry| !entry.unsent)
            .map(|entry| &entry.item)
    }

    #[cfg(feature = "host")]
    fn messages(&self) -> impl DoubleEndedIterator<Item = (&DosiItem, bool, Cow<'_, str>)> {
        self.items().filter_map(|item| {
            let (person, text) = match &item.body {
                DosiBody::Person { text, attachments } => {
                    (true, super::DosiAttachment::words(text, attachments))
                }
                DosiBody::Text {
                    text, live: false, ..
                } => (false, Cow::Borrowed(text.as_str())),
                DosiBody::Question {
                    question,
                    answer: Some(answer),
                    ..
                } => (
                    false,
                    Cow::Owned(format!("{question} ({})", answer.join(", "))),
                ),
                _ => return None,
            };
            Some((item, person, text))
        })
    }

    #[cfg(feature = "host")]
    pub(super) fn search(&self, words: &str) -> Vec<super::DosiFound> {
        let words = words
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        self.messages()
            .rev()
            .filter_map(|(item, person, text)| {
                let lower = text.to_lowercase();
                let first = words.iter().map(|word| lower.find(word)).min()??;
                Some(super::DosiFound {
                    id: item.id.clone(),
                    at: item.at,
                    person,
                    text: around(&text, original_byte(&text, first)),
                })
            })
            .take(SEARCH_LIMIT)
            .collect()
    }

    #[cfg(feature = "host")]
    pub(super) fn read(&self, id: &str) -> Option<Vec<super::DosiFound>> {
        let at = self.messages().position(|(item, _, _)| item.id == id)?;
        Some(
            self.messages()
                .skip(at.saturating_sub(NEIGHBORS))
                .take(at.min(NEIGHBORS) + 1 + NEIGHBORS)
                .map(|(item, person, text)| super::DosiFound {
                    id: item.id.clone(),
                    at: item.at,
                    person,
                    text: clip(&text, READ_MESSAGE_BYTES),
                })
                .collect(),
        )
    }

    pub(super) fn item(&self, id: &str) -> Option<&DosiItem> {
        self.entries
            .iter()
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

    pub(super) fn withdraw(&mut self, turn: &str) {
        self.withdrawn.insert(turn.to_owned());
    }

    pub(super) fn reveal(&mut self, turn: &str) {
        self.withdrawn.remove(turn);
    }

    #[cfg(feature = "host")]
    pub(super) fn latest(&self) -> u64 {
        self.entries
            .iter()
            .filter_map(|entry| entry.sequence)
            .max()
            .unwrap_or_default()
    }

    #[cfg(feature = "host")]
    pub(super) fn turn(&self) -> Option<&str> {
        self.turn.as_deref()
    }

    #[cfg(feature = "host")]
    pub(super) fn begin(
        &mut self,
        turn: String,
        person: Option<(&str, Vec<super::DosiAttachment>)>,
        voice: Option<DosiVoice>,
    ) -> Option<DosiItem> {
        self.turn = Some(turn);
        self.voice = voice;
        self.blocks.clear();
        self.tools.clear();
        self.hidden.clear();
        person.map(|(text, attachments)| {
            self.push(DosiBody::Person {
                text: text.to_owned(),
                attachments,
            })
        })
    }

    #[cfg(feature = "host")]
    pub(super) fn end(&mut self) {
        self.turn = None;
    }

    #[cfg(feature = "host")]
    pub(super) fn push(&mut self, body: DosiBody) -> DosiItem {
        let item = DosiItem {
            id: Uuid::now_v7().to_string(),
            turn: self
                .turn
                .clone()
                .unwrap_or_else(|| Uuid::now_v7().to_string()),
            at: now(),
            computer: None,
            body,
        };
        self.place(item.clone());
        item
    }

    pub(super) fn clear_failure(&mut self, turn: &str) {
        self.entries
            .retain(|entry| !entry.unsent || entry.item.turn != turn);
    }

    pub(super) fn show_failure(&mut self, item: DosiItem, notice: DosiItem) {
        self.entries.retain(|entry| entry.item.id != item.id);
        let at = self
            .entries
            .iter()
            .position(|entry| entry.item.id > item.id)
            .unwrap_or(self.entries.len());
        for (index, item) in [item, notice].into_iter().enumerate() {
            self.entries.insert(
                at + index,
                Entry {
                    item,
                    sequence: None,
                    mine: true,
                    unsent: true,
                },
            );
        }
        self.bound();
    }

    pub(super) fn place(&mut self, item: DosiItem) {
        self.entries.push_back(Entry {
            item,
            sequence: None,
            mine: true,
            unsent: false,
        });
        self.bound();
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

    pub(super) fn upsert(
        &mut self,
        mut item: DosiItem,
        sequence: u64,
        mine: bool,
        restoring: bool,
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
            entry.sequence = Some(entry.sequence.map_or(sequence, |known| known.max(sequence)));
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
                unsent: false,
            },
        );
        self.bound();
        true
    }

    fn bound(&mut self) {
        self.entries.retain_back(MAX_ITEMS);
    }

    #[cfg(feature = "host")]
    pub(super) fn foreign_since(&self, seen: u64) -> Vec<&DosiItem> {
        self.shown()
            .filter(|entry| !entry.mine && entry.sequence.is_some_and(|sequence| sequence > seen))
            .map(|entry| &entry.item)
            .collect()
    }

    fn find(&mut self, id: &str) -> Option<&mut DosiItem> {
        self.entries
            .iter_mut()
            .rev()
            .map(|entry| &mut entry.item)
            .find(|item| item.id == id)
    }

    #[cfg(feature = "host")]
    fn block(
        &mut self,
        block: &str,
        body: impl FnOnce() -> DosiBody,
    ) -> Option<(&mut DosiItem, &mut Block)> {
        let known = self.blocks.get(block).and_then(|known| {
            self.entries
                .iter()
                .rposition(|entry| entry.item.id == known.item)
        });
        let position = known.unwrap_or_else(|| {
            let item = self.push(body()).id;
            self.blocks.insert(
                block.to_owned(),
                Block {
                    item,
                    clipped: false,
                    began: None,
                    cues: Cues::default(),
                },
            );
            self.entries.len() - 1
        });
        Some((
            &mut self.entries.get_mut(position)?.item,
            self.blocks.get_mut(block)?,
        ))
    }

    #[cfg(feature = "host")]
    pub(super) fn apply(&mut self, event: Event) -> Option<Applied> {
        match event {
            Event::TextDelta { block, text } => self.stream(&block, text, false).map(Applied::Live),
            Event::ReasoningDelta { block, text } => {
                self.stream(&block, text, true).map(Applied::Live)
            }
            Event::TextDone { block, text } => self.text_done(&block, text).map(Applied::Item),
            Event::ReasoningDone { block, text } => {
                self.reasoning_done(&block, &text).map(Applied::Item)
            }
            Event::ToolStart { id, name, input } => {
                self.tool_start(id, &name, &input).map(Applied::Item)
            }
            Event::ToolEnd { id, failed, output } => {
                self.tool_end(&id, failed, &output).map(Applied::Item)
            }
            Event::Conversation(_)
            | Event::SessionMissing
            | Event::TurnEnd { .. }
            | Event::Reply(_) => None,
        }
    }

    #[cfg(feature = "host")]
    fn stream(&mut self, block: &str, more: String, reasoning: bool) -> Option<String> {
        if more.is_empty() {
            return None;
        }
        let soniox = self.voice == Some(DosiVoice::Soniox);
        let (item, writing) = self.block(block, || {
            if reasoning {
                DosiBody::Reasoning {
                    text: String::new(),
                    live: true,
                    seconds: None,
                }
            } else {
                DosiBody::Text {
                    text: String::new(),
                    live: true,
                    emotion: None,
                }
            }
        })?;
        if writing.clipped {
            return None;
        }
        if soniox
            && let DosiBody::Text {
                text,
                emotion,
                live: true,
            } = &mut item.body
        {
            writing.clipped = writing.cues.append(text, emotion, more, true);
            return (!text.trim().is_empty()).then(|| item.id.clone());
        }
        let current = super::live::growing_mut(&mut item.body)?;
        if reasoning {
            writing.began.get_or_insert_with(Instant::now);
        }
        writing.clipped = append_clipped(current, &more, MAX_TEXT_BYTES);
        Some(item.id.clone())
    }

    #[cfg(feature = "host")]
    fn text_done(&mut self, block: &str, more: String) -> Option<DosiItem> {
        if more.trim().is_empty() && !self.blocks.contains_key(block) {
            return None;
        }
        let mut emotion = None;
        let text = if more.is_empty() {
            let existing = self
                .blocks
                .get(block)
                .and_then(|writing| self.entries.iter().rfind(|e| e.item.id == writing.item))
                .and_then(|entry| match &entry.item.body {
                    DosiBody::Text {
                        text, emotion: e, ..
                    } => Some((text.clone(), *e)),
                    _ => None,
                });
            let Some((mut text, mut existing_emotion)) = existing else {
                return None;
            };
            if self.voice == Some(DosiVoice::Soniox)
                && let Some(writing) = self.blocks.get_mut(block)
                && writing.cues.pending()
            {
                writing
                    .cues
                    .append(&mut text, &mut existing_emotion, String::new(), false);
            }
            emotion = existing_emotion;
            text
        } else if self.voice == Some(DosiVoice::Soniox) {
            let mut text = String::new();
            Cues::default().append(&mut text, &mut emotion, more, false);
            text
        } else {
            clip(&more, MAX_TEXT_BYTES)
        };
        if text.trim().is_empty() {
            if let Some(writing) = self.blocks.remove(block) {
                self.entries.retain(|entry| entry.item.id != writing.item);
            }
            return None;
        }
        let (item, _) = self.block(block, || DosiBody::Text {
            text: String::new(),
            live: false,
            emotion: None,
        })?;
        item.body = DosiBody::Text {
            text,
            live: false,
            emotion,
        };
        Some(item.clone())
    }

    #[cfg(feature = "host")]
    fn reasoning_done(&mut self, block: &str, text: &str) -> Option<DosiItem> {
        let (item, writing) = self.block(block, || DosiBody::Reasoning {
            text: String::new(),
            live: false,
            seconds: None,
        })?;
        let seconds = writing
            .began
            .take()
            .map(|start| u32::try_from(start.elapsed().as_secs()).unwrap_or(u32::MAX));
        let text = match &item.body {
            DosiBody::Reasoning { text: streamed, .. } if text.is_empty() => streamed.clone(),
            _ => clip(text, MAX_TEXT_BYTES),
        };
        item.body = DosiBody::Reasoning {
            text,
            live: false,
            seconds,
        };
        Some(item.clone())
    }

    #[cfg(feature = "host")]
    fn tool_start(
        &mut self,
        id: String,
        name: &str,
        input: &serde_json::Value,
    ) -> Option<DosiItem> {
        let Shown::Receipt(receipt) = receipt::of(name, input) else {
            self.hidden.insert(id);
            return None;
        };
        let item = self.push(DosiBody::Tool {
            action: receipt.action,
            target: receipt.target,
            text: receipt.text,
            status: DosiToolStatus::Running,
            output: None,
        });
        self.tools.insert(id, item.id.clone());
        Some(item)
    }

    #[cfg(feature = "host")]
    fn tool_end(&mut self, id: &str, failed: bool, output: &str) -> Option<DosiItem> {
        if self.hidden.contains(id) {
            return None;
        }
        let item_id = self.tools.get(id)?.clone();
        let item = self.find(&item_id)?;
        if let DosiBody::Tool {
            status,
            output: shown,
            ..
        } = &mut item.body
        {
            *status = if failed {
                DosiToolStatus::Failed
            } else {
                DosiToolStatus::Done
            };
            let output = output.trim();
            *shown = (!output.is_empty()).then(|| clip(output, MAX_OUTPUT_BYTES));
        }
        Some(item.clone())
    }

    #[cfg(feature = "host")]
    pub(super) fn unfinished(&self) -> Option<(&str, Vec<&DosiItem>)> {
        let turn = self.turn()?;
        let mut items = self
            .entries
            .iter()
            .rev()
            .filter(|entry| entry.mine && entry.item.turn == turn)
            .map(|entry| &entry.item)
            .filter(|item| super::live::unfinished(&item.body) && !blank_reply(item))
            .take(super::live::MAX_LIVE_ITEMS)
            .collect::<Vec<_>>();
        items.reverse();
        Some((turn, items))
    }

    #[cfg(feature = "host")]
    pub(super) fn settle(&mut self, interrupted: bool) -> Vec<DosiItem> {
        let Some(turn) = self.turn.clone() else {
            return Vec::new();
        };
        if self.voice == Some(DosiVoice::Soniox) {
            // An interrupted provider need not send TextDone. Release any literal partial prefix.
            for block in self
                .blocks
                .values_mut()
                .filter(|block| block.cues.pending())
            {
                if let Some(entry) = self
                    .entries
                    .iter_mut()
                    .rfind(|entry| entry.item.id == block.item)
                    && let DosiBody::Text {
                        text,
                        emotion,
                        live: true,
                    } = &mut entry.item.body
                {
                    block.cues.append(text, emotion, String::new(), false);
                }
            }
        }
        self.entries
            .retain(|entry| !entry.mine || entry.item.turn != turn || !blank_reply(&entry.item));
        let mut changed = Vec::new();
        for entry in self
            .entries
            .iter_mut()
            .filter(|entry| entry.mine && entry.item.turn == turn)
        {
            let body = finished(entry.item.body.clone(), interrupted);
            if body != entry.item.body {
                entry.item.body = body;
                changed.push(entry.item.clone());
            }
        }
        changed
    }

    pub(super) fn answer(
        &mut self,
        id: &str,
        choices: Vec<String>,
    ) -> Result<DosiItem, crate::text::Text> {
        let closed = || text!("This question is closed.");
        let item = self.find(id).ok_or_else(closed)?;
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
        Ok(item.clone())
    }

    pub(super) fn close(&mut self, id: &str) -> Option<DosiItem> {
        let item = self.find(id)?;
        let DosiBody::Question { answer, .. } = &mut item.body else {
            return None;
        };
        if answer.is_some() {
            return None;
        }
        *answer = Some(Vec::new());
        Some(item.clone())
    }

    #[cfg(feature = "host")]
    pub(super) fn close_questions(&mut self, only_mine: bool) -> Vec<DosiItem> {
        let mut changed = Vec::new();
        for entry in &mut self.entries {
            if (entry.mine || !only_mine)
                && let DosiBody::Question { answer, .. } = &mut entry.item.body
                && answer.is_none()
            {
                *answer = Some(Vec::new());
                changed.push(entry.item.clone());
            }
        }
        changed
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
        items.push(entry.item.clone());
    }
    items.reverse();
    DosiPage { items, earlier }
}

fn size(item: &DosiItem) -> usize {
    match &item.body {
        DosiBody::Person { text, attachments } => {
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

#[cfg(feature = "host")]
pub(super) fn finished(body: DosiBody, interrupted: bool) -> DosiBody {
    match body {
        DosiBody::Text { text, emotion, .. } => DosiBody::Text {
            text,
            live: false,
            emotion,
        },
        DosiBody::Reasoning { text, seconds, .. } => DosiBody::Reasoning {
            text,
            live: false,
            seconds,
        },
        DosiBody::Tool {
            action,
            target,
            text,
            status: DosiToolStatus::Running,
            output,
        } => DosiBody::Tool {
            action,
            target,
            text,
            status: if interrupted {
                DosiToolStatus::Failed
            } else {
                DosiToolStatus::Done
            },
            output,
        },
        other => other,
    }
}

#[cfg(feature = "host")]
pub(super) fn tone(message: &str) -> DosiTone {
    let lower = message.to_ascii_lowercase();
    if [
        "/login",
        "log in",
        "login",
        "sign in",
        "authenticat",
        "api key",
        "401",
        "unauthorized",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        DosiTone::SignIn
    } else {
        DosiTone::Failed
    }
}
