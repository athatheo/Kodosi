use std::collections::{HashMap, HashSet};

use super::{
    AskBody, ChatAnswer, ChatAsk, ChatBody, ChatChange, ChatChild, ChatClip, ChatCommand,
    ChatFacts, ChatGiven, ChatHelper, ChatItem, ChatNow, ChatPeer, ChatPerson, ChatPicture,
    ChatQueued, ChatSetting, ChatSnapshot, ChatSource, ChatState, ChatTask, ChatTool, ChatUpdate,
    MOST_ASKS, MOST_COMMANDS, MOST_ITEMS, MOST_OUTPUT, MOST_QUEUED, MOST_SETTINGS, MOST_TARGET,
    MOST_TASKS, MOST_TEXT, ToolDetail, ToolKind, ToolState,
    mention::{Message, picture},
};

const MOST_SIZES: usize = 1024;

// Providers can recycle a request number after a reconnect. Viewers only
// answer the particular question they saw, by its own unique ID.
pub(super) struct OpenAsk {
    pub(super) id: String,
    shown: ChatAsk,
}

impl ChatBody {
    fn affects_activity(&self) -> bool {
        matches!(self, Self::Tool { tool } if tool.kind == ToolKind::Agent || tool.in_background())
    }

    fn streaming_text(&mut self, kind: ToolKind) -> Option<&mut String> {
        let Self::Tool { tool } = self else {
            return None;
        };
        if !tool.state.is_open() {
            return None;
        }
        match (kind, &mut tool.detail) {
            (ToolKind::Plan, Some(ToolDetail::Plan { text })) => Some(text),
            (ToolKind::Command, Some(ToolDetail::Command { output, .. })) => Some(output),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Activity {
    helpers: Vec<ChatHelper>,
    pub(super) background: u32,
}

impl Activity {
    pub(super) fn helper_count(&self) -> u8 {
        u8::try_from(self.helpers.len()).unwrap_or(u8::MAX)
    }

    fn of(items: &[ChatItem]) -> Self {
        let mut activity = Self::default();
        let mut seen = HashSet::new();
        for item in items {
            let ChatBody::Tool { tool } = &item.body else {
                continue;
            };
            if tool.state.is_open() && tool.in_background() {
                activity.background += 1;
            }
            if tool.kind != ToolKind::Agent {
                continue;
            }
            // A delegation can finish while its workers are still running.
            // Multiple calls (launch, message, wait) can refer to the same
            // worker. Its live state is reflected on all of those cards.
            if let Some(ToolDetail::Agent { children, .. }) = &tool.detail
                && !children.is_empty()
            {
                for child in children {
                    if child.state == ToolState::Running && seen.insert(&child.id) {
                        activity.helpers.push(ChatHelper {
                            id: format!("child:{}", child.id),
                            name: if child.name.is_empty() {
                                child.id.clone()
                            } else {
                                child.name.clone()
                            },
                            task: child.model.clone(),
                            steps: 0,
                            doing: None,
                            said: child.text.clone(),
                        });
                    }
                }
            } else if tool.state == ToolState::Running && tool.name != super::codex::DELEGATION {
                let mut helper = ChatHelper {
                    id: item.id.clone(),
                    name: String::new(),
                    task: tool.target.clone(),
                    steps: 0,
                    doing: None,
                    said: String::new(),
                };
                if let Some(ToolDetail::Agent {
                    name,
                    steps,
                    doing,
                    said,
                    ..
                }) = &tool.detail
                {
                    helper.name.clone_from(name);
                    helper.steps = *steps;
                    helper.doing.clone_from(doing);
                    helper.said.clone_from(said);
                }
                activity.helpers.push(helper);
            }
        }
        activity
    }
}

impl ChatTool {
    // A shell may keep producing output after the foreground answer. The
    // provider decides when that can happen. A later turn does not own it.
    fn end_turn(&mut self, commands_continue: bool) {
        if let Some(ToolDetail::Command { background, .. }) = &mut self.detail {
            *background = commands_continue && self.state == ToolState::Running;
            if *background {
                return;
            }
        }
        self.state = ToolState::Stopped;
    }

    pub(super) fn hosted(name: &str, kind: ToolKind, state: ToolState) -> Self {
        Self {
            name: start_of(name, MOST_TARGET).to_owned(),
            kind,
            state,
            target: String::new(),
            detail: None,
            pictures: Vec::new(),
        }
    }

    pub(super) fn in_background(&self) -> bool {
        matches!(
            self.detail,
            Some(ToolDetail::Command {
                background: true,
                ..
            })
        )
    }
}

#[derive(Default)]
pub(super) struct Chat {
    // A pipe can outlive both the provider and the conversation it displayed.
    destination: String,
    revision: u64,
    turn_since: u64,
    state: ChatState,
    now: Option<ChatNow>,
    published: (ChatState, Option<ChatNow>),
    facts: ChatFacts,
    items: Vec<ChatItem>,
    activity: Activity,
    activity_dirty: bool,
    asks: Vec<OpenAsk>,
    returned: usize,
    queued: Vec<ChatQueued>,
    tasks: Vec<ChatTask>,
    commands: Vec<ChatCommand>,
    settings: Vec<ChatSetting>,
    peers: Vec<ChatPeer>,
    changes: Vec<ChatChange>,
    made: u64,
    home: Option<String>,
    sizes: HashMap<String, (u32, u32)>,
}

// A history page can overlap live rows in several places. Keep the live
// order even when the provider lists parallel commands in completion order.
pub(super) struct History<'a> {
    pub(super) chat: Chat,
    live: &'a [ChatItem],
    gaps: Vec<(Option<String>, usize)>,
}

impl History<'_> {
    pub(super) fn before(&mut self, id: &str) {
        if let Some(index) = self.live.iter().position(|item| item.id == id) {
            self.gaps.push((None, index));
        }
    }

    pub(super) fn after(&mut self, id: &str) -> Option<&ChatBody> {
        self.advance(|item| item.id == id)
    }

    pub(super) fn after_turn(&mut self) {
        self.advance(|item| matches!(item.body, ChatBody::Turn { .. }));
    }

    fn advance(&mut self, matches: impl Fn(&ChatItem) -> bool) -> Option<&ChatBody> {
        let last = self.gaps.last().map_or(0, |(_, index)| *index);
        let found = last + self.live[last..].iter().position(matches)?;
        // Use a row ID because older history can fall out of the bounded window.
        let boundary = self.chat.items.last().map(|item| item.id.clone());
        let mut index = found + 1;
        if self
            .live
            .get(index)
            .is_some_and(|item| matches!(item.body, ChatBody::Sources { .. }))
        {
            index += 1;
        }
        self.gaps.push((boundary, index));
        Some(&self.live[found].body)
    }
}

impl Chat {
    pub(super) fn at_home(home: Option<String>) -> Self {
        Self {
            destination: uuid::Uuid::now_v7().to_string(),
            home,
            ..Self::default()
        }
    }

    pub(super) fn home(&self) -> Option<&str> {
        self.home.as_deref()
    }

    pub(super) fn destination(&self) -> &str {
        &self.destination
    }

    pub(super) fn snapshot(&mut self) -> ChatSnapshot {
        ChatSnapshot {
            destination: self.destination.clone(),
            revision: self.revision,
            state: self.state,
            now: self.status().cloned(),
            facts: self.facts.clone(),
            items: self.items.clone(),
            asks: self.shown_asks(),
            queued: self.queued.clone(),
            tasks: self.tasks.clone(),
            helpers: self.activity().helpers.clone(),
            commands: self.commands.clone(),
            settings: self.settings.clone(),
            peers: self.peers.clone(),
        }
    }

    pub(super) fn only_grew(&self) -> bool {
        self.state == self.published.0
            && !self.changes.is_empty()
            && self.changes.iter().all(|change| {
                matches!(
                    change,
                    ChatChange::Text { .. } | ChatChange::ToolText { .. }
                )
            })
    }

    pub(super) fn take(&mut self) -> Option<ChatUpdate> {
        // A row can start or finish showing progress without a provider
        // state change. Decide once after folding the whole batch.
        let now = self.status();
        if self.state != self.published.0 || now != self.published.1.as_ref() {
            let now = now.cloned();
            self.published = (self.state, now.clone());
            self.changes.push(ChatChange::State {
                state: self.state,
                now,
            });
        }
        if self.changes.is_empty() {
            return None;
        }
        self.activity();
        self.revision += 1;
        Some(ChatUpdate {
            revision: self.revision,
            changes: std::mem::take(&mut self.changes),
        })
    }

    fn name(&mut self, letter: char) -> String {
        self.made += 1;
        format!("{letter}{}", self.made)
    }

    pub(super) fn push(&mut self, at: u64, body: ChatBody) -> String {
        let id = self.name('i');
        self.push_named(id.clone(), at, body);
        id
    }

    pub(super) fn read_queued(&mut self, id: String, at: u64, body: ChatBody) {
        self.unqueue(&id);
        self.push_named(id, at, body);
    }

    // Project history separately so replay cannot answer a question, alter the
    // queue or close a turn that is still streaming.
    pub(super) fn restore_history(&mut self, load: impl FnOnce(&mut History<'_>)) {
        let mut history = History {
            chat: Self {
                made: self.made,
                home: self.home.clone(),
                facts: self.facts.clone(),
                ..Self::default()
            },
            live: &self.items,
            gaps: Vec::new(),
        };
        load(&mut history);
        let History { chat, gaps, .. } = history;
        self.made = chat.made;
        let mut rows = chat.items;
        // Work back from the newest gap. Even a full transcript can be
        // missing a recent reply. Only newer rows take priority over it.
        let mut cut = 0;
        for (boundary, index) in gaps.into_iter().rev().chain([(None, 0)]) {
            let newer = self.items.len() - index;
            if rows.is_empty() || newer >= MOST_ITEMS {
                break;
            }
            let start = boundary
                .and_then(|id| rows.iter().rposition(|item| item.id == id))
                .map_or(0, |i| i + 1);
            if start == rows.len() {
                continue;
            }
            let skip = Self::outside_window(&rows, MOST_ITEMS - newer);
            if skip < rows.len() {
                self.insert_rows(index, rows.split_off(start.max(skip)));
            }
            if skip > start {
                cut = index;
                break;
            }
        }
        // Removing the old prefix earlier would shift the remaining indices.
        self.trim_from(cut);
    }

    fn insert_rows(&mut self, index: usize, rows: Vec<ChatItem>) {
        let items = rows
            .into_iter()
            .map(|mut item| {
                item.body = self.sized(item.body);
                item
            })
            .collect::<Vec<_>>();
        self.activity_dirty |= items.iter().any(|item| item.body.affects_activity());
        self.items.splice(index..index, items.iter().cloned());
        self.changes.push(ChatChange::Insert {
            index: index as u32,
            items,
        });
    }

    fn sources_id(parent: &str) -> String {
        format!("{parent}:sources")
    }

    pub(super) fn set_sources(&mut self, parent: &str, at: u64, sources: Vec<ChatSource>) {
        if sources.is_empty() {
            return;
        }
        let Some(index) = self.items.iter().rposition(|row| row.id == parent) else {
            return;
        };
        let id = Self::sources_id(parent);
        let body = ChatBody::Sources { sources };
        if index + 1 == self.items.len() {
            self.push_named(id, at, body);
        } else if self.items[index + 1].id == id {
            self.put(&id, body);
        } else if index > 0 || self.items.len() < MOST_ITEMS {
            // Parallel replies and background tools can finish out of order.
            self.insert_rows(index + 1, vec![ChatItem { id, at, body }]);
            self.trim();
        }
    }

    fn push_named(&mut self, id: String, at: u64, body: ChatBody) {
        if matches!(body, ChatBody::Turn { .. }) {
            // One provider batch can finish a turn and start the next.
            self.turn_since = self.revision + 1;
        }
        let item = ChatItem {
            id,
            at,
            body: self.sized(body),
        };
        self.activity_dirty |= item.body.affects_activity();
        self.items.push(item.clone());
        self.changes.push(ChatChange::Item { item });
        self.trim();
    }

    // Keep a source list only while the preceding message or tool is visible.
    fn outside_window(items: &[ChatItem], room: usize) -> usize {
        let skip = items.len().saturating_sub(room);
        skip + usize::from(
            items
                .get(skip)
                .is_some_and(|row| matches!(row.body, ChatBody::Sources { .. })),
        )
    }

    fn trim(&mut self) {
        self.trim_from(0);
    }

    fn trim_from(&mut self, floor: usize) {
        let skip = floor.max(self.items.len().saturating_sub(MOST_ITEMS));
        let count = skip
            + usize::from(
                self.items
                    .get(skip)
                    .is_some_and(|row| matches!(row.body, ChatBody::Sources { .. })),
            );
        if count == 0 {
            return;
        }
        for oldest in self.items.drain(..count) {
            self.activity_dirty |= oldest.body.affects_activity();
            Self::forget(&mut self.changes, &oldest.id);
            self.changes.push(ChatChange::Remove { id: oldest.id });
        }
    }

    fn forget(changes: &mut Vec<ChatChange>, id: &str) {
        // Keep the indices of pending history changes valid until publication.
        let history = changes
            .iter()
            .any(|change| matches!(change, ChatChange::Insert { .. }));
        changes.retain(|change| match change {
            ChatChange::Item { item } => history || item.id != id,
            ChatChange::Text { id: text, .. } | ChatChange::ToolText { id: text, .. } => text != id,
            _ => true,
        });
    }

    pub(super) fn body(&self, id: &str) -> Option<&ChatBody> {
        self.items
            .iter()
            .rev()
            .find(|item| item.id == id)
            .map(|item| &item.body)
    }

    pub(super) fn tool(&self, id: &str) -> Option<&ChatTool> {
        match self.body(id)? {
            ChatBody::Tool { tool } => Some(tool),
            _ => None,
        }
    }

    pub(super) fn put(&mut self, id: &str, body: ChatBody) {
        let body = self.sized(body);
        let Some(item) = self.items.iter_mut().rev().find(|item| item.id == id) else {
            return;
        };
        if item.body == body {
            return;
        }
        self.activity_dirty |= item.body.affects_activity() || body.affects_activity();
        item.body = body;
        let item = item.clone();
        self.publish(item);
    }

    fn publish(&mut self, item: ChatItem) {
        let id = &item.id;
        self.changes
            .retain(|change| !matches!(change, ChatChange::Text { id: text, .. } | ChatChange::ToolText { id: text, .. } if text == id));
        let earlier = self.changes.iter_mut().find(
            |change| matches!(change, ChatChange::Item { item: earlier } if &earlier.id == id),
        );
        match earlier {
            Some(change) => *change = ChatChange::Item { item },
            None => self.changes.push(ChatChange::Item { item }),
        }
    }

    pub(super) fn change_tool(&mut self, id: &str, change: impl FnOnce(&mut ChatTool)) {
        let Some(mut tool) = self.tool(id).cloned() else {
            return;
        };
        change(&mut tool);
        self.put(
            id,
            ChatBody::Tool {
                tool: Box::new(tool),
            },
        );
    }

    // Launch, message and wait can each show the same child. Visit the
    // retained rows once and publish only the ones that actually changed.
    pub(super) fn change_children(&mut self, change: impl Fn(&ChatChild) -> Option<ChatChild>) {
        for index in 0..self.items.len() {
            let row = &mut self.items[index];
            let ChatBody::Tool { tool } = &mut row.body else {
                continue;
            };
            let Some(ToolDetail::Agent { children, .. }) = &mut tool.detail else {
                continue;
            };
            let mut changed = false;
            for child in children {
                if let Some(next) = change(child) {
                    *child = next;
                    changed = true;
                }
            }
            if changed {
                self.activity_dirty = true;
                let item = row.clone();
                self.publish(item);
            }
        }
    }

    pub(super) fn mcp_progress(&mut self, id: &str, message: &str) {
        let Some(row) = self.items.iter_mut().rev().find(|row| row.id == id) else {
            return;
        };
        let ChatBody::Tool { tool } = &mut row.body else {
            return;
        };
        let Some(ToolDetail::Mcp { output, .. }) = &mut tool.detail else {
            return;
        };
        let progress = super::agent::mcp_text(message);
        if !tool.state.is_open() || progress.is_empty() || output == progress {
            return;
        }
        progress.clone_into(output);
        let item = row.clone();
        self.publish(item);
    }

    pub(super) fn write_tool(&mut self, id: &str, kind: ToolKind, more: &str) {
        if more.is_empty() {
            return;
        }
        let Some(item) = self.items.iter_mut().rev().find(|item| item.id == id) else {
            return;
        };
        let Some(preview) = item.body.streaming_text(kind) else {
            return;
        };
        let (more, limit, clip) = if kind == ToolKind::Plan {
            let more = start_of(more, MOST_TEXT.saturating_sub(preview.len()));
            if more.is_empty() {
                return;
            }
            preview.push_str(more);
            (more, MOST_TEXT, None)
        } else {
            (more, MOST_OUTPUT, append_output(preview, more))
        };

        // A new row needs its whole body. Otherwise keep just one append and
        // one cut per tool until the next frame, even for very large bursts.
        let pending = self.changes.iter_mut().rev().find(|change| match change {
            ChatChange::Item { item } => item.id == id,
            ChatChange::ToolText { id: earlier, .. } => earlier == id,
            _ => false,
        });
        if let Some(ChatChange::Item { item: row }) = pending
            && let Some(text) = row.body.streaming_text(kind)
        {
            if clip.is_some() {
                text.clone_from(preview);
            } else {
                text.push_str(more);
            }
            return;
        }
        // The last cut subsumes earlier ones unless a multibyte boundary
        // shifted the prefix. In that case retain only the fresh preview.
        if let Some(ChatChange::ToolText {
            text,
            clip: earlier,
            ..
        }) = pending
            && text.len() + more.len() <= limit
            && earlier
                .as_ref()
                .zip(clip.as_ref())
                .is_none_or(|(a, b)| a.head == b.head)
        {
            text.push_str(more);
            if clip.is_some() {
                *earlier = clip;
            } else if let Some(earlier) = earlier {
                earlier.tail += more.encode_utf16().count() as u32;
            }
            return;
        }
        let (text, clip) = if pending.is_some() || more.len() > limit {
            (
                preview.clone(),
                Some(ChatClip {
                    head: 0,
                    tail: preview.encode_utf16().count() as u32,
                    separator: String::new(),
                }),
            )
        } else {
            (more.to_owned(), clip)
        };
        let next = ChatChange::ToolText {
            id: id.to_owned(),
            text,
            clip,
        };
        match pending {
            Some(change) => *change = next,
            None => self.changes.push(next),
        }
    }

    pub(super) fn write(&mut self, id: &str, more: &str) {
        let Some(item) = self.items.iter_mut().rev().find(|item| item.id == id) else {
            return;
        };
        let (ChatBody::Text { text, .. } | ChatBody::Reasoning { text, .. }) = &mut item.body
        else {
            return;
        };
        let room = MOST_TEXT.saturating_sub(text.len());
        let more = start_of(more, room);
        if more.is_empty() {
            return;
        }
        text.push_str(more);
        let pending = self
            .changes
            .iter_mut()
            .rev()
            .find_map(|change| match change {
                ChatChange::Text { id: earlier, text } if earlier == id => Some(text),
                ChatChange::Item {
                    item:
                        ChatItem {
                            id: earlier,
                            body: ChatBody::Text { text, .. } | ChatBody::Reasoning { text, .. },
                            ..
                        },
                } if earlier == id => Some(text),
                _ => None,
            });
        if let Some(text) = pending {
            text.push_str(more);
        } else {
            self.changes.push(ChatChange::Text {
                id: id.to_owned(),
                text: more.to_owned(),
            });
        }
    }

    // Complete each live row once. The provider knows which jobs outlive this turn.
    pub(super) fn finish_open(
        &mut self,
        commands_continue: bool,
        mut include: impl FnMut(&str, &ChatTool) -> bool,
    ) {
        for index in 0..self.items.len() {
            let item = &mut self.items[index];
            match &mut item.body {
                ChatBody::Text { live, .. } | ChatBody::Reasoning { live, .. } if *live => {
                    *live = false
                }
                ChatBody::Tool { tool } if tool.state.is_open() && include(&item.id, tool) => {
                    self.activity_dirty |= tool.kind == ToolKind::Agent || tool.in_background();
                    tool.end_turn(commands_continue);
                    self.activity_dirty |= tool.in_background();
                }
                _ => continue,
            }
            let item = item.clone();
            self.publish(item);
        }
    }

    pub(super) fn finish_text(&mut self, id: &str) {
        let Some(item) = self.items.iter_mut().rev().find(|item| item.id == id) else {
            return;
        };
        match &mut item.body {
            ChatBody::Text { live, .. } | ChatBody::Reasoning { live, .. } if *live => {
                *live = false
            }
            _ => return,
        }
        let item = item.clone();
        self.publish(item);
    }

    pub(super) fn remove(&mut self, id: &str) {
        self.remove_row(id);
        self.remove_row(&Self::sources_id(id));
    }

    fn remove_row(&mut self, id: &str) {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        if self.items.len() != before {
            self.activity_dirty = true;
            Self::forget(&mut self.changes, id);
            self.changes.push(ChatChange::Remove { id: id.to_owned() });
        }
    }

    pub(super) fn items(&self) -> &[ChatItem] {
        &self.items
    }

    // Text and command output deltas cannot change the roster. Share the
    // same projection between the session count and every client's drawer.
    pub(super) fn activity(&mut self) -> &Activity {
        if self.activity_dirty {
            self.activity_dirty = false;
            let next = Activity::of(&self.items);
            if next.helpers != self.activity.helpers {
                self.changes
                    .retain(|change| !matches!(change, ChatChange::Helpers { .. }));
                self.changes.push(ChatChange::Helpers {
                    helpers: next.helpers.clone(),
                });
            }
            self.activity = next;
        }
        &self.activity
    }

    // Claude reports its own count, which includes jobs outside the visible history.
    pub(super) fn count_background_commands(&mut self) {
        let background = self.activity().background;
        if self.facts.background != background {
            self.change_facts(|facts| facts.background = background);
        }
    }

    pub(super) fn asks(&self) -> &[OpenAsk] {
        &self.asks
    }

    fn shown_asks(&self) -> Vec<ChatAsk> {
        self.asks.iter().map(|open| open.shown.clone()).collect()
    }

    pub(super) fn provider_ask(&self, shown: &str, answer: &ChatAnswer) -> Option<&str> {
        let open = self.asks.iter().find(|open| open.shown.id == shown)?;
        if matches!(answer, ChatAnswer::Always)
            && !matches!(
                open.shown.body,
                AskBody::Permission {
                    always: Some(_),
                    ..
                }
            )
        {
            return None;
        }
        Some(&open.id)
    }

    // A displayed question may already have a person answering it and a
    // provider waiting. Leave excess requests to the provider's fallback.
    pub(super) fn can_ask(&self, id: &str) -> bool {
        !id.is_empty()
            && (self.asks.len() < MOST_ASKS || self.asks.iter().any(|open| open.id == id))
    }

    pub(super) fn ask(&mut self, mut ask: ChatAsk) {
        debug_assert!(self.can_ask(&ask.id));
        let id = std::mem::replace(&mut ask.id, uuid::Uuid::now_v7().to_string());
        self.asks.retain(|open| open.id != id);
        self.asks.push(OpenAsk { id, shown: ask });
        self.tell_asks();
    }

    pub(super) fn close_asks(&mut self, over: impl Fn(&OpenAsk) -> bool) -> Vec<String> {
        let closed = self
            .asks
            .iter()
            .filter(|ask| over(ask))
            .map(|ask| ask.id.clone())
            .collect::<Vec<_>>();
        if !closed.is_empty() {
            self.asks.retain(|ask| !closed.contains(&ask.id));
            self.tell_asks();
        }
        closed
    }

    fn tell_asks(&mut self) {
        self.changes
            .retain(|change| !matches!(change, ChatChange::Asks { .. }));
        self.changes.push(ChatChange::Asks {
            asks: self.shown_asks(),
        });
    }

    // Returned messages stay visible and removable, outside the dispatch queue.
    pub(super) fn queued(&self) -> &[ChatQueued] {
        &self.queued[self.returned..]
    }

    pub(super) fn return_pending(&mut self) {
        if self.queued().is_empty() {
            return;
        }
        let reason = text!("This message was not sent to the new conversation.").to_string();
        for queued in &mut self.queued[self.returned..] {
            queued.given = None;
            queued.starting = false;
            queued.terminal = false;
            queued.refused = Some(reason.clone());
        }
        self.returned = self.queued.len();
        self.tell_queued();
    }

    pub(super) fn return_unconfirmed(&mut self, id: &str) {
        if self.queued().first().is_some_and(|queued| queued.id == id) {
            self.returned += 1;
            self.refuse(
                id,
                Some(
                    text!("Delivery is unconfirmed. Check the conversation before sending again.")
                        .to_string(),
                ),
            );
        }
    }

    pub(super) fn is_full(&self) -> bool {
        self.queued.len() >= MOST_QUEUED
    }

    pub(super) fn queue(
        &mut self,
        message: impl Into<Message>,
        by: Option<ChatPerson>,
        pictured: Vec<String>,
    ) -> Option<String> {
        self.enqueue(message.into(), by, pictured, false)
    }

    pub(super) fn queue_prompt(&mut self, text: &str, by: Option<ChatPerson>) -> Option<String> {
        if text.trim().is_empty() || text.len() > super::MOST_MESSAGE {
            return None;
        }
        self.enqueue(text.to_owned().into(), by, Vec::new(), true)
    }

    fn enqueue(
        &mut self,
        message: Message,
        by: Option<ChatPerson>,
        pictured: Vec<String>,
        literal: bool,
    ) -> Option<String> {
        if self.is_full() {
            return None;
        }
        let id = self.name('q');
        let shown = pictured
            .iter()
            .map(|path| self.sized_picture(picture(path)))
            .collect();
        self.queued.push(ChatQueued {
            id: id.clone(),
            text: message.words,
            mentions: message.mentions,
            handoff: message.handoff,
            pictures: shown,
            files: message.files,
            said: message.said,
            literal,
            pictured,
            by,
            refused: None,
            terminal: false,
            given: None,
            starting: false,
        });
        self.tell_queued();
        Some(id)
    }

    pub(super) fn know_size(&mut self, name: String, size: (u32, u32)) {
        if self.sizes.len() >= MOST_SIZES {
            self.sizes.clear();
        }
        self.sizes.insert(name, size);
    }

    fn sized_picture(&self, picture: ChatPicture) -> ChatPicture {
        match self.sizes.get(&picture.name) {
            Some(&(width, height)) if picture.width == 0 && picture.height == 0 => ChatPicture {
                width,
                height,
                ..picture
            },
            _ => picture,
        }
    }

    fn sized(&self, mut body: ChatBody) -> ChatBody {
        let pictures = match &mut body {
            ChatBody::Person { pictures, .. } | ChatBody::Pictures { pictures, .. } => pictures,
            ChatBody::Tool { tool } => &mut tool.pictures,
            _ => return body,
        };
        for picture in pictures.iter_mut() {
            *picture = self.sized_picture(std::mem::take(picture));
        }
        body
    }

    pub(super) fn unqueue(&mut self, id: &str) -> Option<ChatQueued> {
        let index = self.queued.iter().position(|queued| queued.id == id)?;
        let queued = self.queued.remove(index);
        if index < self.returned {
            self.returned -= 1;
        }
        self.tell_queued();
        Some(queued)
    }

    pub(super) fn refuse(&mut self, id: &str, reason: Option<String>) {
        self.change_queued(id, |queued| {
            queued.refused = reason;
            queued.given = None;
            queued.starting = false;
        });
    }

    pub(super) fn in_terminal(&mut self, id: &str) {
        self.change_queued(id, |queued| {
            queued.terminal = true;
            queued.starting = false;
        });
    }

    pub(super) fn give(&mut self, id: &str, given: ChatGiven) {
        let starts = self.state == ChatState::Idle
            && given == ChatGiven::Turn
            && self.queued().first().is_some_and(|first| first.id == id)
            && self
                .queued()
                .iter()
                .skip(1)
                .all(|next| next.given.is_none());
        self.change_queued(id, |queued| {
            queued.given = Some(given);
            queued.starting = starts && !queued.terminal && queued.refused.is_none();
        });
    }

    pub(super) fn take_back(&mut self, id: &str) {
        self.change_queued(id, |queued| {
            queued.given = None;
            queued.starting = false;
        });
    }

    pub(super) fn take_back_all(&mut self) {
        let mut changed = false;
        for queued in &mut self.queued {
            if queued.given.is_some() || queued.starting {
                queued.given = None;
                queued.starting = false;
                changed = true;
            }
        }
        if changed {
            self.tell_queued();
        }
    }

    fn change_queued(&mut self, id: &str, change: impl FnOnce(&mut ChatQueued)) {
        if let Some(queued) = self.queued.iter_mut().find(|queued| queued.id == id) {
            change(queued);
            self.tell_queued();
        }
    }

    fn tell_queued(&mut self) {
        self.changes
            .retain(|change| !matches!(change, ChatChange::Queued { .. }));
        self.changes.push(ChatChange::Queued {
            queued: self.queued.clone(),
        });
    }

    pub(super) fn set_tasks(&mut self, tasks: impl IntoIterator<Item = ChatTask>) {
        let tasks = tasks
            .into_iter()
            .take(MOST_TASKS)
            .map(|task| ChatTask {
                text: start_of(&task.text, MOST_TARGET).to_owned(),
                ..task
            })
            .collect::<Vec<_>>();
        if tasks == self.tasks {
            return;
        }
        self.tasks = tasks;
        self.changes
            .retain(|change| !matches!(change, ChatChange::Tasks { .. }));
        self.changes.push(ChatChange::Tasks {
            tasks: self.tasks.clone(),
        });
    }

    pub(super) fn set_commands(&mut self, commands: impl IntoIterator<Item = ChatCommand>) {
        let commands = commands.into_iter().take(MOST_COMMANDS).collect::<Vec<_>>();
        if commands == self.commands {
            return;
        }
        self.commands = commands;
        self.changes
            .retain(|change| !matches!(change, ChatChange::Commands { .. }));
        self.changes.push(ChatChange::Commands {
            commands: self.commands.clone(),
        });
    }

    pub(super) fn set_peers(&mut self, peers: Vec<ChatPeer>) {
        if peers == self.peers {
            return;
        }
        self.peers = peers;
        self.changes
            .retain(|change| !matches!(change, ChatChange::Peers { .. }));
        self.changes.push(ChatChange::Peers {
            peers: self.peers.clone(),
        });
    }

    pub(super) fn settings(&self) -> &[ChatSetting] {
        &self.settings
    }

    pub(super) fn set_settings(&mut self, settings: impl IntoIterator<Item = ChatSetting>) {
        let settings = settings
            .into_iter()
            .take(MOST_SETTINGS)
            .map(|mut setting| {
                setting.refusal = self
                    .settings
                    .iter()
                    .find(|known| known.key == setting.key)
                    .and_then(|known| known.refusal.clone());
                setting
            })
            .collect::<Vec<_>>();
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        self.tell_settings();
    }

    pub(super) fn change_setting(&mut self, key: &str, change: impl FnOnce(&mut ChatSetting)) {
        if let Some(setting) = self.settings.iter_mut().find(|setting| setting.key == key) {
            change(setting);
            self.tell_settings();
        }
    }

    pub(super) fn forget_refusals(&mut self) {
        if self
            .settings
            .iter()
            .any(|setting| setting.refusal.is_some())
        {
            for setting in &mut self.settings {
                setting.refusal = None;
            }
            self.tell_settings();
        }
    }

    fn tell_settings(&mut self) {
        self.changes
            .retain(|change| !matches!(change, ChatChange::Settings { .. }));
        self.changes.push(ChatChange::Settings {
            settings: self.settings.clone(),
        });
    }

    pub(super) fn facts(&self) -> &ChatFacts {
        &self.facts
    }

    pub(super) fn change_facts(&mut self, change: impl FnOnce(&mut ChatFacts)) {
        let mut facts = self.facts.clone();
        change(&mut facts);
        if facts == self.facts {
            return;
        }
        self.facts = facts;
        self.changes
            .retain(|change| !matches!(change, ChatChange::Facts { .. }));
        self.changes.push(ChatChange::Facts {
            facts: Box::new(self.facts.clone()),
        });
    }

    pub(super) fn can_stop(&self, revision: u64) -> bool {
        matches!(self.state, ChatState::Working | ChatState::Asking)
            && (self.turn_since..=self.revision).contains(&revision)
    }

    pub(super) fn set_state(&mut self, state: ChatState, now: Option<ChatNow>) {
        if state == self.state && now == self.now {
            return;
        }
        if matches!(self.state, ChatState::Idle | ChatState::Away) {
            self.turn_since = self.revision + 1;
        }
        self.state = state;
        self.now = now;
    }

    // A live reply, thought or plan is its own progress indicator. Keep
    // unrelated work visible even when the previous stream is still open.
    fn status(&self) -> Option<&ChatNow> {
        if self.state != ChatState::Working || !self.asks.is_empty() {
            return None;
        }
        let now = self.now.as_ref();
        if matches!(
            now,
            Some(ChatNow::Retrying | ChatNow::Waiting | ChatNow::Compacting)
        ) {
            return now;
        }
        if let Some(ChatItem {
            id,
            body: ChatBody::Tool { tool },
            ..
        }) = self.items.last()
            && tool.state.is_open()
            && tool.state != ToolState::Asking
            && matches!(&tool.detail, Some(ToolDetail::Plan { text }) if !text.is_empty())
            && (now.is_none() || matches!(now, Some(ChatNow::Tool { item }) if item == id))
        {
            return None;
        }
        if matches!(now, Some(ChatNow::Tool { .. })) {
            return now;
        }
        for item in self.items.iter().rev() {
            match &item.body {
                ChatBody::Person { .. } | ChatBody::Turn { .. } | ChatBody::Note { .. } => break,
                ChatBody::Text { live: true, .. }
                    if matches!(now, None | Some(ChatNow::Writing)) =>
                {
                    return None;
                }
                ChatBody::Reasoning { text, live: true }
                    if !text.is_empty() && matches!(now, None | Some(ChatNow::Thinking)) =>
                {
                    return None;
                }
                _ => {}
            }
        }
        now.or(Some(&ChatNow::Thinking))
    }

    pub(super) fn has_reset(&self) -> bool {
        matches!(self.changes.first(), Some(ChatChange::Reset { .. }))
    }

    pub(super) fn reset(&mut self) {
        self.activity = Activity::default();
        self.activity_dirty = false;
        self.items.clear();
        self.asks.clear();
        self.tasks.clear();
        self.changes.retain(|change| {
            matches!(
                change,
                ChatChange::Facts { .. }
                    | ChatChange::Queued { .. }
                    | ChatChange::Commands { .. }
                    | ChatChange::Settings { .. }
                    | ChatChange::Peers { .. }
            )
        });
        self.destination = uuid::Uuid::now_v7().to_string();
        self.changes.insert(
            0,
            ChatChange::Reset {
                destination: self.destination.clone(),
            },
        );
        self.take_back_all();
    }
}

pub(super) fn start_of(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

pub(super) fn joined<'a>(
    parts: impl Iterator<Item = &'a str>,
    separator: &str,
    most: usize,
) -> String {
    let mut result = String::new();
    for part in parts.filter(|part| !part.is_empty()) {
        if !result.is_empty() {
            result.push_str(start_of(separator, most - result.len()));
        }
        let room = most - result.len();
        result.push_str(start_of(part, room));
        if part.len() >= room {
            break;
        }
    }
    result
}

const BREAK: &str = "\n…\n";

fn ends(text: &str, budget: usize) -> (&str, &str) {
    let head = start_of(text, budget * 3 / 5);
    let tail = text.ceil_char_boundary(text.len() - (budget - head.len()));
    (head, &text[tail..])
}

fn append_output(output: &mut String, more: &str) -> Option<ChatClip> {
    if more.len() > 2 * MOST_OUTPUT {
        // Neither end of the preview can reach the middle of this piece.
        output.push_str(start_of(more, MOST_OUTPUT));
        output.push_str(&more[more.ceil_char_boundary(more.len() - MOST_OUTPUT)..]);
    } else {
        output.push_str(more);
    }
    if output.len() <= MOST_OUTPUT {
        return None;
    }
    let (head, tail) = ends(output, MOST_OUTPUT - BREAK.len());
    let clip = ChatClip {
        head: head.encode_utf16().count() as u32,
        tail: tail.encode_utf16().count() as u32,
        separator: BREAK.to_owned(),
    };
    output.replace_range(head.len()..output.len() - tail.len(), BREAK);
    Some(clip)
}

pub(super) fn ends_of(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let Some(budget) = most.checked_sub(BREAK.len()) else {
        return start_of(text, most).to_owned();
    };
    let (head, tail) = ends(text, budget);
    format!("{head}{BREAK}{tail}")
}
