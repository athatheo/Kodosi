//! What Codex says and does in a turn.

use serde_json::Value;

use super::{
    Codex, DELEGATION,
    tools::{change, command, end, mcp_call, other, pictures_of, plan, show, state_of},
};
use crate::chat::{
    facts::ChatNow,
    host::{
        MOST_TARGET, MOST_TEXT,
        agents::{
            bodies::{answer, reasoning, sources, writing},
            items::is_name,
        },
        cut::{joined, start_of},
        json::{list, number, text, words},
        places::Places,
        state::Chat,
    },
    items::ChatNote,
    steps::{ToolDetail, ToolKind, ToolState},
};

pub(crate) fn message_visible(item: &Value) -> bool {
    let moderation = &item["moderation"];
    match text(&moderation["display"], "mode") {
        "show" => true,
        "" => moderation["moderated"] != true,
        _ => false,
    }
}

impl Codex {
    pub(super) fn message(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        let words = text(item, "text");
        if !message_visible(item) || (done && item["text"] == "") {
            self.items.retract(chat, id);
        } else if done {
            self.items.finish(chat, id, at, words, answer);
        } else if !words.is_empty() && !self.items.knows(id) {
            self.items.show(chat, id, at, answer(words, true));
        }
        if done && self.now == Some(ChatNow::Writing) && !writing(chat) {
            self.now = None;
        }
    }

    fn identify_stream(&mut self, params: &Value) {
        if let Some(turn) = &mut self.turn
            && turn.id.is_none()
            && !turn.review_root(text(params, "turnId"))
        {
            turn.id = words(params, "turnId");
        }
    }

    pub(super) fn piece(&mut self, chat: &mut Chat, method: &str, params: &Value, at: u64) {
        let id = text(params, "itemId");
        let more = text(params, "delta");
        if !is_name(id) || more.is_empty() {
            return;
        }
        let known = self.items.get(id);
        if known.is_none() && self.turn.is_none() {
            return;
        }
        match (method, known) {
            ("item/agentMessage/delta", _) => {
                if self.items.grow(chat, id, at, more, answer) {
                    self.identify_stream(params);
                    self.now = Some(ChatNow::Writing);
                }
            }
            (_, Some(item)) => chat.grow(item, more),
            ("item/plan/delta", None) => {
                self.identify_stream(params);
                let item = self.items.show(chat, id, at, plan(more, false));
                self.now = Some(ChatNow::Tool { item });
            }
            _ => {}
        }
    }

    pub(super) fn summary_delta(&mut self, chat: &mut Chat, params: &Value, at: u64) {
        let id = text(params, "itemId");
        let more = text(params, "delta");
        if !is_name(id) || more.is_empty() {
            return;
        }
        let index = number(params, "summaryIndex");
        let part = self.summary_part.as_ref();
        let next = part.is_some_and(|(last, part)| last == id && *part != index);
        let more = if next { &format!("\n\n{more}") } else { more };
        if !self.items.grow(chat, id, at, more, reasoning) {
            return;
        }
        self.identify_stream(params);
        self.summary_part = Some((id.to_owned(), index));
        self.now = Some(ChatNow::Thinking);
    }

    fn summary(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        if !is_name(id) {
            return;
        }
        // `content` and textDelta are model-private; only the separate summary is displayable.
        let summary = joined(
            list(item, "summary").filter_map(Value::as_str),
            "\n\n",
            MOST_TEXT,
        );
        if done {
            self.items.finish(chat, id, at, &summary, reasoning);
        } else if !summary.is_empty() && !self.items.knows(id) {
            self.items.show(chat, id, at, reasoning(&summary, true));
        }
        if !done {
            self.summary_part = item["summary"]
                .as_array()
                .and_then(|parts| parts.len().checked_sub(1))
                .map(|index| (id.to_owned(), index as u64));
            self.now = Some(ChatNow::Thinking);
        } else if self.now == Some(ChatNow::Thinking) {
            self.now = None;
        }
    }

    pub(super) fn item(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        if !is_name(id) {
            return;
        }
        match text(item, "type") {
            "agentMessage" => self.message(chat, item, at, done),
            "reasoning" => self.summary(chat, item, at, done),
            "subAgentActivity" if !done || self.items.knows(id) => {}
            "subAgentActivity" => self.activity(chat, item, at),
            _ => self.row(chat, item, at, done),
        }
    }

    /// What has a row of its own: a step, a message of the person, a plan or a note.
    fn row(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let (id, kind) = (text(item, "id"), text(item, "type"));
        let detail = match kind {
            DELEGATION => Some(self.collab(chat, item)),
            "mcpToolCall" => Some(mcp_call(item)),
            _ => None,
        };
        // It waits for its helpers, and each of them has a step of its own.
        if matches!(&detail, Some(ToolDetail::Agent { name, children, .. })
            if name == "wait" && children.is_empty())
        {
            return;
        }
        let known = self.items.get(id).cloned();
        if done
            && let Some(shown) = &known
            && matches!(&self.now, Some(ChatNow::Tool { item }) if item == shown)
        {
            self.now = None;
        }
        let shown = match (kind, known) {
            ("userMessage", None) => self.said_by_person(chat, item, at),
            ("contextCompaction", None) => self.compacts(chat, at, done),
            ("plan", None) => Some(chat.push(at, plan(text(item, "text"), done))),
            ("plan", Some(shown)) if done => {
                chat.put(&shown, plan(text(item, "text"), true));
                None
            }
            ("commandExecution" | "fileChange", known) if done || known.is_none() => {
                worked(chat, item, at, done, known)
            }
            (_, None) => began(chat, item, at, done, detail),
            (_, Some(shown)) if done => {
                ended(chat, item, at, &shown, detail);
                None
            }
            _ => None,
        };
        if let Some(shown) = shown {
            if !done && chat.tool(&shown).is_some() {
                self.now = Some(ChatNow::Tool {
                    item: shown.clone(),
                });
            }
            self.items.remember(chat, id, shown);
        }
        if done && kind == "plan" {
            self.plan = self.items.get(id).cloned();
        }
        if done
            && kind == "webSearch"
            && let Some(shown) = self.items.get(id)
        {
            chat.set_sources(shown, at, sources(list(item, "results")));
        }
    }

    /// What an edit changes, as far as Codex knows it while it waits or runs.
    pub(super) fn patched(&mut self, chat: &mut Chat, params: &Value, at: u64) {
        let id = text(params, "itemId");
        if !is_name(id) {
            return;
        }
        let known = self.items.get(id);
        if known.is_none_or(|row| {
            chat.tool(row).is_some_and(|tool| {
                tool.state == ToolState::Running
                    && matches!(tool.kind, ToolKind::Edit | ToolKind::Write)
            })
        }) && let Some(tool) = change(params, &Places::of(chat))
        {
            if let Some(row) = known {
                chat.put(row, tool);
            } else {
                self.items.show(chat, id, at, tool);
            }
        }
    }

    fn compacts(&mut self, chat: &mut Chat, at: u64, done: bool) -> Option<String> {
        self.now = (!done).then_some(ChatNow::Compacting);
        let shown = done.then(|| chat.push(at, ChatNote::Compacted))?;
        if self.turn.is_none() {
            self.command_tail = Some(shown.clone());
        }
        Some(shown)
    }
}

/// The step of a command or of changed files. Gives its name in the chat when it is new.
fn worked(
    chat: &mut Chat,
    item: &Value,
    at: u64,
    done: bool,
    known: Option<String>,
) -> Option<String> {
    let places = &Places::of(chat);
    let before = known.as_deref().and_then(|id| chat.tool(id)).cloned();
    let stopped = before
        .as_ref()
        .is_some_and(|tool| tool.state == ToolState::Stopped);
    let mut tool = if text(item, "type") == "fileChange" {
        change(item, places).or(before)?
    } else {
        before.unwrap_or_else(|| command(item, places))
    };
    end(&mut tool, item, done);
    if stopped {
        tool.state = ToolState::Stopped;
    }
    let Some(shown) = known else {
        return Some(chat.push(at, tool));
    };
    chat.put(&shown, tool);
    None
}

/// The new step of any other tool.
fn began(
    chat: &mut Chat,
    item: &Value,
    at: u64,
    done: bool,
    detail: Option<ToolDetail>,
) -> Option<String> {
    let kind = text(item, "type");
    let mut tool = other(kind, item, &Places::of(chat), done)?;
    let (looked_at, for_person) = pictures_of(kind, item);
    tool.pictures = looked_at;
    tool.detail = detail;
    let shown = chat.push(at, tool);
    if done {
        show(chat, at, for_person, item);
    }
    Some(shown)
}

/// How the step of any other tool ended.
fn ended(chat: &mut Chat, item: &Value, at: u64, shown: &str, detail: Option<ToolDetail>) {
    let kind = text(item, "type");
    let state = state_of(item, true);
    let (looked_at, for_person) = pictures_of(kind, item);
    chat.change_tool(shown, |tool| {
        tool.state = state;
        if kind == "webSearch" && !text(item, "query").is_empty() {
            start_of(text(item, "query"), MOST_TARGET).clone_into(&mut tool.target);
        }
        if let Some(detail) = detail {
            tool.detail = Some(detail);
        }
        if !looked_at.is_empty() {
            tool.pictures = looked_at;
        }
    });
    show(chat, at, for_person, item);
}
