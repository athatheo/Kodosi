use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatAsk, ChatBody, ChatCommand, ChatContext, ChatControl,
    ChatCredits, ChatFacts, ChatGiven, ChatMode, ChatNote, ChatNow, ChatPerson, ChatStep, ChatTask,
    ChatTool, MOST_ITEMS, MOST_OUTPUT, MOST_TARGET, MOST_TEXT, PlanChoice, TaskState, ToolDetail,
    ToolKind, ToolState, TurnEnd,
    agent::{
        Agent, Places, Route, Stop, answer, is_command, list, mcp, mcp_text, native_command,
        person, pictured, plan_command, reasoning, remember, retract, show_state, sources,
        stop_open, text, words, writing,
    },
    diff,
    form::Form,
    pictures,
    state::{Chat, ends_of, start_of},
};

pub(crate) const EXTENSION: &str = include_str!("../../links/copilot.mjs");
const DRAWS: &str = "image_generation";
const MOST_HELPERS: usize = 256;
const MOST_SAID: usize = 400;
const MOST_FIELDS: usize = 8;
const MOST_CHANGES: usize = 16;

#[derive(Default)]
pub(super) struct Copilot {
    linked: bool,
    session: Option<String>,
    restoring: bool,
    senders: VecDeque<(String, ChatPerson)>,
    stopping: bool,
    turn: Option<Turn>,
    compacting: Option<String>,
    items: HashMap<String, String>,
    picture_rows: HashMap<String, String>,
    thoughts: HashMap<String, String>,
    helpers: HashMap<String, Helper>,
    asked: HashMap<String, Asked>,
    named: VecDeque<(String, String)>,
    handed: Option<Handed>,
    sent: u64,
    now: Option<ChatNow>,
    held: bool,
    said: Option<(String, Option<ChatPerson>)>,
    planning: bool,
    permissions: Option<ChatMode>,
    tier: Option<String>,
    changes: VecDeque<u64>,
}

#[derive(Default)]
struct Turn {
    id: Option<String>,
    searches: HashMap<u64, String>,
    began: u64,
    stopped: bool,
    failed: bool,
    refuses_messages: bool,
}

struct Helper {
    item: String,
    call: String,
    background: bool,
    calls: Vec<(String, ChatTool)>,
}

struct Asked {
    call: String,
    item: Option<String>,
    kind: AskKind,
    request: Option<String>,
}

enum AskKind {
    Permission { commands: Vec<String> },
    Form(Form),
    Plan { actions: Vec<(PlanChoice, String)> },
}

struct Handed {
    n: u64,
    queued: String,
    text: String,
    by: Option<ChatPerson>,
    into_turn: bool,
    expects_echo: bool,
    uncertain: bool,
}

impl Copilot {
    pub(super) const NAME: &'static str = "copilot";

    fn show(&self, chat: &mut Chat) {
        chat.count_background_commands();
        let now = if self.compacting.is_some() {
            Some(ChatNow::Compacting)
        } else {
            self.now.clone()
        };
        show_state(
            chat,
            self.linked,
            self.turn.is_some() || self.compacting.is_some(),
            now,
        );
    }

    fn hello(&mut self, chat: &mut Chat, event: &Value) -> Vec<String> {
        let session = words(event, "session");
        if let Some(handed) = self.handed.take() {
            chat.return_unconfirmed(&handed.queued);
        }
        if session.is_none() || session != self.session {
            chat.return_pending();
        }
        let closed = chat.close_asks(|_| true);
        chat.reset();
        *self = Self {
            linked: true,
            session,
            planning: text(event, "mode") == "plan",
            permissions: permissions(text(event, "permissions")),
            tier: words(event, "contextTier"),
            ..Self::default()
        };
        chat.change_facts(|facts| {
            *facts = ChatFacts {
                agent: Some(Self::NAME.to_owned()),
                model: words(event, "model"),
                effort: words(event, "effort"),
                mode: self.mode(),
                folder: words(event, "cwd"),
                context: context(&event["context"]),
                ..ChatFacts::default()
            };
        });
        chat.set_commands(["compact", "plan"].map(native_command));
        closed
    }

    fn rewind(&mut self, chat: &mut Chat) -> Vec<String> {
        chat.return_pending();
        let closed = chat.close_asks(|_| true);
        chat.reset();
        chat.change_facts(|facts| facts.context = None);
        *self = Self {
            linked: true,
            restoring: true,
            session: self.session.take(),
            planning: self.planning,
            permissions: self.permissions,
            tier: self.tier.take(),
            sent: self.sent,
            senders: std::mem::take(&mut self.senders),
            ..Self::default()
        };
        closed
    }

    const fn mode(&self) -> Option<ChatMode> {
        if self.planning {
            Some(ChatMode::Plan)
        } else {
            self.permissions
        }
    }

    fn history(&mut self, chat: &mut Chat, event: &Value) {
        for earlier in list(event, "events") {
            if matches!(
                text(earlier, "type"),
                "session.model_change"
                    | "session.mode_changed"
                    | "session.permissions_changed"
                    | "session.usage_info"
                    | "session.context_cleared"
            ) {
                continue;
            }
            let at = earlier
                .get("at")
                .and_then(Value::as_u64)
                .unwrap_or_default();
            if text(earlier, "type") == "user.message"
                && text(earlier, "agent").is_empty()
                && self.turn.is_some()
            {
                self.end_turn(chat, at, false);
            }
            self.event(chat, earlier, at);
        }
        if event.get("more").and_then(Value::as_bool) != Some(true) {
            self.restoring = false;
            let at = chat.items().last().map_or(0, |item| item.at);
            self.end_turn(chat, at, false);
        }
    }

    fn event(&mut self, chat: &mut Chat, event: &Value, at: u64) -> Vec<String> {
        let data = event.get("data").unwrap_or(&Value::Null);
        let helper = text(event, "agent");
        match text(event, "type") {
            "permission.completed" => return self.decided(chat, data),
            "elicitation.requested" => {
                self.named(text(data, "toolCallId"), text(data, "requestId"));
            }
            "elicitation.completed" | "exit_plan_mode.completed" => {
                return self.settled(chat, data);
            }
            _ if !helper.is_empty() => {
                self.helper_event(chat, helper, event);
                if matches!(
                    text(event, "type"),
                    "subagent.completed" | "subagent.failed" | "tool.execution_complete"
                ) {
                    return self.close_finished(chat, None);
                }
            }
            "user.message" => {
                self.turn.get_or_insert_with(|| Turn {
                    began: at,
                    ..Turn::default()
                });
                self.said_by_person(chat, text(event, "id"), data, at);
            }
            "assistant.turn_start" => {
                let turn = self.turn.get_or_insert_with(|| Turn {
                    began: at,
                    ..Turn::default()
                });
                let id = words(data, "turnId");
                if id != turn.id {
                    turn.id = id;
                    self.end_searches(chat);
                }
                if self.now == Some(ChatNow::Retrying) {
                    self.now = None;
                }
            }
            "assistant.turn_end" if self.current(data) => {
                self.end_searches(chat);
                if let Some(turn) = &mut self.turn {
                    turn.id = None;
                }
            }
            "assistant.server_tool_progress" => self.search(chat, data, at),
            "assistant.service_tier_wait" if self.current(data) => self.retrying(chat, data),
            "session.compaction_start" if text(data, "trigger") != "threshold" => {
                if self.turn.is_some() || text(data, "trigger") == "manual" {
                    self.compacting = Some(words(data, "compactionAttemptId").unwrap_or_default());
                }
            }
            "session.compaction_complete" if text(data, "trigger") != "threshold" => {
                if self.compacting.as_deref() == Some(text(data, "compactionAttemptId")) {
                    self.compacting = None;
                    if text(data, "trigger") == "manual" {
                        let note = if data["success"] == true {
                            ChatNote::Compacted
                        } else {
                            ChatNote::Failed {
                                error: start_of(text(data, "error"), MOST_TARGET).to_owned(),
                                text: "/compact".to_owned(),
                            }
                        };
                        chat.push(at, ChatBody::Note { note });
                    }
                }
            }
            "assistant.message_start" if !self.items.contains_key(text(data, "messageId")) => {
                self.now = Some(ChatNow::Writing);
            }
            "assistant.reasoning_delta" => self.thought(chat, data, at, false),
            "assistant.reasoning" => self.thought(chat, data, at, true),
            "assistant.message_delta" => {
                let id = text(data, "messageId");
                let more = text(data, "deltaContent");
                match self.items.get(id) {
                    Some(item)
                        if matches!(chat.body(item), Some(ChatBody::Text { live: true, .. })) =>
                    {
                        chat.write(item, more)
                    }
                    Some(_) => return Vec::new(),
                    None if !id.is_empty() && !more.is_empty() => {
                        let item = chat.push(at, answer(more, true));
                        remember(&mut self.items, chat, id, item);
                    }
                    None => {}
                }
                self.now = Some(ChatNow::Writing);
            }
            "assistant.message" => self.message(chat, data, at),
            "tool.execution_start" => self.tool(chat, data, at),
            "tool.shell_output" => {
                if let Some(item) = self.items.get(text(data, "toolCallId")) {
                    chat.write_tool(item, ToolKind::Command, text(data, "text"));
                }
            }
            "tool.execution_progress" => {
                if let Some(item) = self.items.get(text(data, "toolCallId")) {
                    chat.mcp_progress(item, text(data, "progressMessage"));
                }
            }
            "tool.execution_complete" => return self.complete(chat, data, at),
            "session.usage_info" => {
                chat.change_facts(|facts| facts.context = context(data));
            }
            "session.context_cleared" => chat.change_facts(|facts| facts.context = None),
            "session.context_changed" => {
                if let Some(folder) = words(data, "cwd") {
                    chat.change_facts(|facts| facts.folder = Some(folder));
                }
            }
            "session.model_change" => {
                let model = words(data, "newModel");
                let switched = model.is_some() && model != chat.facts().model;
                let tier = words(data, "contextTier");
                let resized = (switched || data.get("contextTier").is_some()) && self.tier != tier;
                if resized {
                    self.tier = tier;
                }
                chat.change_facts(|facts| {
                    if switched || resized {
                        facts.context = None;
                    }
                    facts.model = model.or_else(|| facts.model.take());
                    if switched || data.get("reasoningEffort").is_some() {
                        facts.effort = words(data, "reasoningEffort");
                    }
                });
            }
            "session.mode_changed" => {
                self.planning = text(data, "newMode") == "plan";
                chat.change_facts(|facts| facts.mode = self.mode());
            }
            "session.permissions_changed" => {
                if let Some(changed) = permissions(text(data, "mode")) {
                    self.permissions = Some(changed);
                    chat.change_facts(|facts| facts.mode = self.mode());
                }
            }
            "abort" => {
                self.compacting = None;
                if let Some(turn) = &mut self.turn {
                    turn.stopped = true;
                }
            }
            "session.error" => {
                self.compacting = None;
                if let Some(turn) = &mut self.turn {
                    turn.failed = true;
                }
                chat.push(
                    at,
                    ChatBody::Note {
                        note: ChatNote::Failed {
                            error: start_of(text(data, "errorType"), MOST_TARGET).to_owned(),
                            text: start_of(text(data, "message"), MOST_TARGET).to_owned(),
                        },
                    },
                );
            }
            idle @ ("assistant.idle" | "session.idle") => {
                if let Some(turn) = &mut self.turn {
                    turn.stopped |= data["aborted"] == true;
                }
                return self.end_turn(chat, at, idle == "assistant.idle");
            }
            _ => {}
        }
        Vec::new()
    }

    fn current(&self, data: &Value) -> bool {
        self.turn.as_ref().and_then(|turn| turn.id.as_deref()) == Some(text(data, "turnId"))
    }

    fn search(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let (Some(turn), Some(index)) = (&mut self.turn, data["outputIndex"].as_u64()) else {
            return;
        };
        if turn.id.is_none() || text(data, "kind") != "web_search" {
            return;
        }
        let state = match text(data, "status") {
            "in_progress" | "searching" => ToolState::Running,
            "completed" => ToolState::Done,
            _ => return,
        };
        if let Some(item) = turn.searches.get(&index) {
            if state == ToolState::Done {
                Self::finish_search(chat, &mut self.now, item, state);
            }
            return;
        }
        if turn.searches.len() >= MOST_ITEMS {
            return;
        }
        let tool = ChatTool::hosted("web_search", ToolKind::Web, state);
        let item = chat.push(
            at,
            ChatBody::Tool {
                tool: Box::new(tool),
            },
        );
        if state == ToolState::Running {
            self.now = Some(ChatNow::Tool { item: item.clone() });
        }
        turn.searches.insert(index, item);
    }

    fn finish_search(chat: &mut Chat, now: &mut Option<ChatNow>, item: &str, state: ToolState) {
        if matches!(now, Some(ChatNow::Tool { item: shown }) if shown == item) {
            *now = None;
        }
        if chat.tool(item).is_some_and(|tool| tool.state.is_open()) {
            chat.change_tool(item, |tool| tool.state = state);
        }
    }

    fn end_searches(&mut self, chat: &mut Chat) {
        if let Some(turn) = &mut self.turn {
            for (_, item) in turn.searches.drain() {
                Self::finish_search(chat, &mut self.now, &item, ToolState::Stopped);
            }
        }
    }

    fn retrying(&mut self, chat: &mut Chat, data: &Value) {
        self.end_searches(chat);
        for id in list(data, "discardedMessageIds").filter_map(Value::as_str) {
            retract(&mut self.items, chat, id);
        }
        for id in list(data, "discardedReasoningIds").filter_map(Value::as_str) {
            retract(&mut self.thoughts, chat, id);
        }
        self.now = Some(ChatNow::Retrying);
    }

    fn helper_event(&mut self, chat: &mut Chat, id: &str, event: &Value) {
        let data = &event["data"];
        let kind = text(event, "type");
        let call = text(data, "toolCallId");
        if kind == "subagent.started" {
            let Some(item) = self.items.get(call) else {
                return;
            };
            if self.helpers.contains_key(id)
                || self.helpers.len() >= MOST_HELPERS
                || !chat
                    .tool(item)
                    .is_some_and(|tool| tool.kind == ToolKind::Agent)
            {
                return;
            }
            self.helpers.insert(
                id.to_owned(),
                Helper {
                    item: item.clone(),
                    call: call.to_owned(),
                    background: text(data, "executionMode") == "background",
                    calls: Vec::new(),
                },
            );
            chat.change_tool(item, |tool| {
                if let Some(ToolDetail::Agent { name, .. }) = &mut tool.detail
                    && let Some(label) =
                        words(data, "agentDisplayName").or_else(|| words(data, "agentName"))
                {
                    *name = label;
                }
            });
            return;
        }
        if kind == "tool.execution_start"
            && self.helpers.values().map(|h| h.calls.len()).sum::<usize>() >= MOST_ITEMS
        {
            return;
        }
        let Some(helper) = self.helpers.get_mut(id) else {
            return;
        };
        match kind {
            "tool.execution_start" | "tool.execution_complete" => {
                let started = kind == "tool.execution_start";
                let known = helper.calls.iter().position(|(key, _)| key == call);
                if started {
                    if call.is_empty() || known.is_some() {
                        return;
                    }
                    helper
                        .calls
                        .push((call.to_owned(), described(data, &Places::of(chat))));
                } else if let Some(index) = known {
                    helper.calls.remove(index);
                    if index < helper.calls.len() {
                        return;
                    }
                } else {
                    return;
                }
                chat.change_tool(&helper.item, |tool| {
                    if let Some(ToolDetail::Agent { steps, doing, .. }) = &mut tool.detail {
                        *steps = steps.saturating_add(u32::from(started));
                        *doing = helper.calls.last().map(|(_, next)| ChatStep {
                            kind: next.kind,
                            target: next.target.clone(),
                        });
                    }
                });
            }
            "assistant.message" => {
                let content = text(data, "content");
                if !content.is_empty() {
                    chat.change_tool(&helper.item, |tool| {
                        if let Some(ToolDetail::Agent { said, .. }) = &mut tool.detail {
                            start_of(content, MOST_SAID).clone_into(said);
                        }
                    });
                }
            }
            "subagent.completed" | "subagent.failed" if call.is_empty() || call == helper.call => {
                chat.change_tool(&helper.item, |tool| {
                    if tool.state.is_open() {
                        tool.state = if data["cancelled"] == true {
                            ToolState::Stopped
                        } else if kind == "subagent.failed" {
                            ToolState::Failed
                        } else {
                            ToolState::Done
                        };
                    }
                    if let Some(ToolDetail::Agent { doing, .. }) = &mut tool.detail {
                        *doing = None;
                    }
                });
                self.helpers.remove(id);
            }
            _ => {}
        }
    }

    fn said_by_person(&mut self, chat: &mut Chat, id: &str, data: &Value, at: u64) {
        let said = text(data, "content");
        let pictures = list(data, "attachments")
            .filter(|attached| is_picture(attached))
            .map(|attached| {
                pictures::of(attached)
                    .filter(|got| !got.name.is_empty())
                    .unwrap_or_else(|| pictures::named(text(attached, "path")))
            })
            .collect::<Vec<_>>();
        if said.is_empty() && pictures.is_empty() {
            return;
        }
        if let Some(handed) = self.handed.take_if(|handed| handed.text == said) {
            if let Some(author) = &handed.by
                && !id.is_empty()
                && id.len() <= MOST_TARGET
            {
                if self.senders.len() == MOST_ITEMS {
                    self.senders.pop_front();
                }
                self.senders.push_back((id.to_owned(), author.clone()));
            }
            chat.read_queued(handed.queued, at, pictured(said, handed.by, pictures));
        } else {
            self.held = false;
            let by = if self.restoring {
                self.senders
                    .iter()
                    .rev()
                    .find(|(event, _)| event == id)
                    .map(|(_, by)| by.clone())
            } else {
                None
            };
            chat.push(at, pictured(said, by, pictures));
        }
    }

    fn message(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let id = text(data, "messageId");
        let said = text(data, "content");
        let empty = said.trim().is_empty();
        if let Some(item) = self.items.get(id) {
            let Some(ChatBody::Text { text, .. }) = chat.body(item) else {
                return;
            };
            if !empty {
                chat.put(item, answer(said, false));
            } else if text.trim().is_empty() {
                chat.remove(item);
            } else {
                chat.finish_text(item);
            }
        } else if empty {
            retract(&mut self.items, chat, id);
        } else {
            let item = chat.push(at, answer(said, false));
            remember(&mut self.items, chat, id, item);
        }
        if let Some(item) = self.items.get(id) {
            chat.set_sources(item, at, sources(list(data, "sources")));
        }
        if matches!(self.now, Some(ChatNow::Writing | ChatNow::Retrying)) {
            self.now = writing(chat).then_some(ChatNow::Writing);
        }
    }

    fn thought(&mut self, chat: &mut Chat, data: &Value, at: u64, done: bool) {
        let id = text(data, "reasoningId");
        if id.is_empty() || id.len() > MOST_TARGET {
            return;
        }
        let shown = text(data, if done { "content" } else { "deltaContent" });
        match self.thoughts.get(id) {
            Some(item) if done && shown.is_empty() => chat.finish_text(item),
            Some(item) if done => chat.put(item, reasoning(shown, false)),
            Some(item)
                if matches!(
                    chat.body(item),
                    Some(ChatBody::Reasoning { live: true, .. })
                ) =>
            {
                chat.write(item, shown)
            }
            None if !shown.is_empty() => {
                let item = chat.push(at, reasoning(shown, !done));
                remember(&mut self.thoughts, chat, id, item);
            }
            _ => return,
        }
        if !done {
            self.now = Some(ChatNow::Thinking);
        } else if self.now == Some(ChatNow::Thinking) {
            self.now = None;
        }
    }

    fn tool(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let call = text(data, "toolCallId");
        if call.is_empty() || self.items.contains_key(call) {
            return;
        }
        let item = chat.push(
            at,
            ChatBody::Tool {
                tool: Box::new(described(data, &Places::of(chat))),
            },
        );
        self.now = Some(ChatNow::Tool { item: item.clone() });
        remember(&mut self.items, chat, call, item);
    }

    fn complete(&mut self, chat: &mut Chat, data: &Value, at: u64) -> Vec<String> {
        let call = text(data, "toolCallId");
        let Some(item) = self.items.get(call).cloned() else {
            return Vec::new();
        };
        if matches!(&self.now, Some(ChatNow::Tool { item: shown }) if *shown == item) {
            self.now = None;
        }
        let result = &data["result"];
        let shown = Some(text(result, "detailedContent"))
            .filter(|shown| !shown.is_empty())
            .unwrap_or_else(|| text(result, "content"));
        let Some(tool) = chat.tool(&item) else {
            return self.close_finished(chat, Some(call));
        };
        let drew = tool.name == DRAWS && !matches!(tool.detail, Some(ToolDetail::Mcp { .. }));
        let file_step = matches!(tool.kind, ToolKind::Read | ToolKind::Write | ToolKind::Edit);
        let (for_person, looked_at): (Vec<_>, Vec<_>) = list(data, "pictures")
            .map(|got| {
                let picture = pictures::of(got).unwrap_or_default();
                (drew || (!file_step && got["shown"] == true), picture)
            })
            .partition(|(for_person, _)| *for_person);
        let prompt = if drew {
            tool.target.clone()
        } else {
            String::new()
        };
        let elapsed = chat
            .items()
            .iter()
            .rev()
            .find(|shown| shown.id == item)
            .filter(|shown| shown.at != 0)
            .and_then(|shown| at.checked_sub(shown.at));
        let success = tool_succeeded(data);
        if !success {
            self.helpers.retain(|_, helper| helper.item != item);
        }
        chat.change_tool(&item, |tool| {
            if tool.kind == ToolKind::Agent
                && self.helpers.values().any(|helper| helper.item == item)
            {
                return;
            }
            if tool.state.is_open() {
                tool.state = if success {
                    ToolState::Done
                } else {
                    ToolState::Failed
                };
            }
            match &mut tool.detail {
                Some(ToolDetail::Mcp {
                    output, error, ms, ..
                }) => {
                    *output = mcp_text(shown).to_owned();
                    *error = mcp_text(text(&data["error"], "message")).to_owned();
                    *ms = elapsed;
                }
                Some(ToolDetail::Command {
                    output, background, ..
                }) => {
                    *background = false;
                    if output.is_empty() {
                        *output = ends_of(shown, MOST_OUTPUT);
                    }
                }
                None if matches!(tool.kind, ToolKind::Edit | ToolKind::Write) => {
                    tool.detail = change(shown, "");
                }
                _ => {}
            }
            tool.pictures = looked_at.into_iter().map(|(_, picture)| picture).collect();
            if success
                && (file_step || drew && for_person.is_empty())
                && let Some(files) = saved_pictures(data, drew)
            {
                if drew || tool.target.is_empty() {
                    tool.target.clone_from(&files);
                }
                tool.picture_target = files;
                if drew {
                    tool.kind = ToolKind::Write;
                    if !prompt.is_empty() {
                        tool.detail = Some(ToolDetail::Output {
                            text: prompt.clone(),
                        });
                    }
                }
            }
        });
        if !for_person.is_empty() {
            let row = chat.push(
                at,
                ChatBody::Pictures {
                    pictures: for_person.into_iter().map(|(_, picture)| picture).collect(),
                    text: prompt,
                },
            );
            remember(&mut self.picture_rows, chat, call, row);
        }
        self.close_finished(chat, Some(call))
    }

    fn picture(&self, chat: &mut Chat, event: &Value) {
        let Some(picture) = pictures::of(event).filter(|picture| !picture.name.is_empty()) else {
            return;
        };
        for slot in list(event, "slots").take(MOST_ITEMS) {
            let call = text(slot, "call");
            if let Some(item) = self.picture_rows.get(call).or_else(|| self.items.get(call))
                && let Some(index) = slot["index"].as_u64().and_then(|n| usize::try_from(n).ok())
            {
                chat.fill_picture(item, index, &picture);
            }
        }
    }

    fn helper_call(&self, call: &str) -> Option<(&Helper, &ChatTool)> {
        self.helpers.values().find_map(|helper| {
            helper
                .calls
                .iter()
                .find(|(key, _)| key == call)
                .map(|(_, tool)| (helper, tool))
        })
    }

    fn close_finished(&mut self, chat: &mut Chat, completed: Option<&str>) -> Vec<String> {
        let ended = chat.close_asks(|open| {
            self.asked.get(&open.id).is_some_and(|ask| {
                completed == Some(ask.call.as_str())
                    || (ask.item.is_none()
                        && matches!(ask.kind, AskKind::Permission { .. })
                        && self.helper_call(&ask.call).is_none())
            })
        });
        for id in &ended {
            self.asked.remove(id);
        }
        ended
    }

    fn waiting(&self, chat: &Chat, name: &str) -> Option<(String, String)> {
        let item = chat
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.body {
                ChatBody::Tool { tool }
                    if tool.name == name
                        && tool.state.is_open()
                        && !matches!(tool.detail, Some(ToolDetail::Mcp { .. })) =>
                {
                    Some(&item.id)
                }
                _ => None,
            })?;
        let call = self
            .items
            .iter()
            .find(|(_, shown)| *shown == item)
            .map(|(call, _)| call.clone())?;
        (!self.asked.values().any(|asked| asked.call == call)).then(|| (call, item.clone()))
    }

    fn ask(&mut self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let request = &event["request"];
        let call = text(request, "toolCallId");
        if !chat.can_ask(ask) || call.is_empty() {
            return;
        }
        let given = change(text(request, "diff"), text(request, "fileName"));
        let (item, tool, helper) = if let Some(item) = self.items.get(call).cloned() {
            chat.change_tool(&item, |tool| {
                tool.state = ToolState::Asking;
                if given.is_some() {
                    tool.detail.clone_from(&given);
                }
            });
            let Some(tool) = chat.tool(&item).cloned() else {
                return;
            };
            (Some(item), tool, String::new())
        } else if let Some((helper, pending)) = self.helper_call(call) {
            let mut tool = pending.clone();
            tool.state = ToolState::Asking;
            if given.is_some() {
                tool.detail = given;
            }
            let task = chat
                .tool(&helper.item)
                .map_or_default(|task| task.target.clone());
            (None, tool, task)
        } else {
            return;
        };
        let mut commands =
            if text(request, "kind") == "shell" && request["canOfferSessionApproval"] == true {
                list(request, "commands")
                    .map(|command| text(command, "identifier"))
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
        let always = AskAlways::rule(commands.join(", "), true);
        if always.is_none() {
            commands.clear();
        }
        chat.ask(ChatAsk {
            id: ask.to_owned(),
            item: item.clone(),
            body: AskBody::Permission {
                tool: Box::new(tool),
                always,
                helper,
            },
        });
        self.asked.insert(
            ask.to_owned(),
            Asked {
                call: call.to_owned(),
                item,
                kind: AskKind::Permission { commands },
                request: None,
            },
        );
    }

    fn form(&mut self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let Some((questions, form)) = Form::copilot(&event["form"]) else {
            return;
        };
        if !chat.can_ask(ask) {
            return;
        }
        let (call, item) = self
            .waiting(chat, "ask_user")
            .map_or((String::new(), None), |(call, item)| (call, Some(item)));
        if let Some(item) = &item {
            chat.change_tool(item, |tool| {
                tool.state = ToolState::Asking;
                tool.detail = Some(ToolDetail::Question {
                    questions: questions.clone(),
                    answers: Vec::new(),
                });
            });
        }
        let request = self
            .named
            .iter()
            .position(|(named, _)| *named == call)
            .and_then(|index| self.named.remove(index))
            .map(|(_, request)| request);
        chat.ask(ChatAsk {
            id: ask.to_owned(),
            item: item.clone(),
            body: AskBody::Question { questions },
        });
        self.asked.insert(
            ask.to_owned(),
            Asked {
                call,
                item,
                kind: AskKind::Form(form),
                request,
            },
        );
    }

    fn named(&mut self, call: &str, request: &str) {
        if request.is_empty() {
            return;
        }
        if let Some(asked) = self.asked.values_mut().find(|asked| {
            matches!(asked.kind, AskKind::Form(_)) && asked.call == call && asked.request.is_none()
        }) {
            asked.request = Some(request.to_owned());
            return;
        }
        if self.named.len() >= MOST_FIELDS {
            self.named.pop_front();
        }
        self.named.push_back((call.to_owned(), request.to_owned()));
    }

    fn plan(&mut self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let plan = &event["plan"];
        let shown = Some(text(plan, "planContent"))
            .filter(|shown| !shown.trim().is_empty())
            .unwrap_or_else(|| text(plan, "summary"));
        if !chat.can_ask(ask) || shown.trim().is_empty() {
            return;
        }
        let shown = start_of(shown, MOST_TEXT).to_owned();
        let recommended = text(plan, "recommendedAction");
        let mut actions = list(plan, "actions")
            .filter_map(Value::as_str)
            .filter_map(|action| Some((plan_choice(action)?, action.to_owned())))
            .collect::<Vec<_>>();
        actions.sort_by_key(|(_, action)| *action != recommended);
        let (call, item) = self
            .waiting(chat, "exit_plan_mode")
            .map_or((String::new(), None), |(call, item)| (call, Some(item)));
        if let Some(item) = &item {
            chat.change_tool(item, |tool| {
                tool.state = ToolState::Asking;
                tool.detail = Some(ToolDetail::Plan {
                    text: shown.clone(),
                });
            });
        }
        chat.ask(ChatAsk {
            id: ask.to_owned(),
            item: item.clone(),
            body: AskBody::Plan {
                text: shown,
                choices: actions.iter().map(|(choice, _)| *choice).collect(),
            },
        });
        self.asked.insert(
            ask.to_owned(),
            Asked {
                call,
                item,
                kind: AskKind::Plan { actions },
                request: words(plan, "requestId"),
            },
        );
    }

    fn decided(&mut self, chat: &mut Chat, data: &Value) -> Vec<String> {
        let call = text(data, "toolCallId");
        let result = text(&data["result"], "kind");
        let state = if result.starts_with("approved") {
            ToolState::Running
        } else if result == "cancelled" {
            ToolState::Stopped
        } else {
            ToolState::Denied
        };
        if let Some(item) = self.items.get(call) {
            chat.change_tool(item, |tool| {
                if tool.state.is_open() {
                    tool.state = state;
                }
            });
        }
        let Some(ask) = self
            .asked
            .iter()
            .find(|(_, asked)| {
                asked.call == call && matches!(asked.kind, AskKind::Permission { .. })
            })
            .map(|(ask, _)| ask.clone())
        else {
            return Vec::new();
        };
        self.asked.remove(&ask);
        chat.close_asks(|open| open.id == ask)
    }

    fn settled(&mut self, chat: &mut Chat, data: &Value) -> Vec<String> {
        let request = text(data, "requestId");
        let Some(ask) = self
            .asked
            .iter()
            .find(|(_, asked)| asked.request.as_deref() == Some(request))
            .map(|(ask, _)| ask.clone())
        else {
            return Vec::new();
        };
        let Some(asked) = self.asked.remove(&ask) else {
            return Vec::new();
        };
        if let Some(item) = &asked.item {
            let refused = data.get("approved").and_then(Value::as_bool) == Some(false)
                || matches!(text(data, "action"), "decline" | "cancel");
            let given = match &asked.kind {
                AskKind::Form(form) if !refused => form.labels(&data["content"]),
                _ => Vec::new(),
            };
            chat.change_tool(item, |tool| {
                if tool.state == ToolState::Asking {
                    tool.state = if refused {
                        ToolState::Denied
                    } else {
                        ToolState::Running
                    };
                }
                if let Some(ToolDetail::Question { answers, .. }) = &mut tool.detail
                    && !given.is_empty()
                {
                    *answers = given;
                }
            });
        }
        chat.close_asks(|open| open.id == ask)
    }

    fn end_turn(&mut self, chat: &mut Chat, at: u64, assistant_idle: bool) -> Vec<String> {
        self.now = None;
        self.compacting = None;
        let Some(turn) = self.turn.take() else {
            chat.finish_open(false, |_, tool| !assistant_idle && tool.in_background());
            return Vec::new();
        };
        self.helpers
            .retain(|_, helper| helper.background && !turn.stopped && !turn.failed);
        chat.finish_open(
            assistant_idle && !turn.stopped && !turn.failed,
            |id, tool| {
                (!assistant_idle || !tool.in_background())
                    && !self.helpers.values().any(|helper| helper.item == id)
            },
        );
        if (turn.stopped || turn.failed)
            && let Some(handed) = &mut self.handed
        {
            handed.uncertain = true;
        }
        if !self.stopping {
            self.retire_handed(chat);
        }
        chat.push(
            at,
            ChatBody::Turn {
                end: if turn.stopped {
                    TurnEnd::Stopped
                } else if turn.failed {
                    TurnEnd::Failed
                } else {
                    TurnEnd::Done
                },
                ms: at.saturating_sub(turn.began),
            },
        );
        self.named.clear();
        let closed = chat.close_asks(|ask| {
            self.asked
                .get(&ask.id)
                .is_none_or(|pending| self.helper_call(&pending.call).is_none())
        });
        for id in &closed {
            self.asked.remove(id);
        }
        closed
    }

    fn retire_handed(&mut self, chat: &mut Chat) {
        if let Some(handed) = self.handed.take() {
            if handed.uncertain {
                chat.return_unconfirmed(&handed.queued);
            } else {
                chat.unqueue(&handed.queued);
            }
        }
    }

    fn did(&mut self, chat: &mut Chat, event: &Value) {
        let n = event.get("n").and_then(Value::as_u64);
        let error = if event["timedOut"] == true {
            Some(
                text!("No answer arrived in time, and Kodosi did not send the request again.")
                    .to_string(),
            )
        } else {
            words(event, "error")
        };
        if event["stop"] == true {
            self.stopping = false;
            if let Some(handed) = &mut self.handed {
                handed.uncertain |= error.is_some();
            }
            if let Some(turn) = &mut self.turn {
                if error.is_some() {
                    turn.stopped = false;
                }
            } else {
                if error.is_none() {
                    self.compacting = None;
                }
                self.retire_handed(chat);
            }
        } else if let Some(at) = self.changes.iter().position(|change| Some(*change) == n) {
            self.changes.remove(at);
        } else {
            self.sent_message(chat, n, error, event);
            return;
        }
        if let Some(error) = error {
            chat.push(
                crate::identity::now_ms(),
                ChatBody::Note {
                    note: ChatNote::Failed {
                        error,
                        text: String::new(),
                    },
                },
            );
        }
    }

    fn sent_message(
        &mut self,
        chat: &mut Chat,
        n: Option<u64>,
        error: Option<String>,
        event: &Value,
    ) {
        let Some(handed) = self.handed.take_if(|handed| Some(handed.n) == n) else {
            return;
        };
        if let Some(error) = error {
            if handed.into_turn {
                if let Some(turn) = &mut self.turn {
                    turn.refuses_messages = true;
                }
            } else if chat.queued_command(&handed.queued) {
                chat.return_message(&handed.queued, error);
            } else {
                chat.refuse(&handed.queued, Some(error));
                self.held = true;
            }
        } else if event["back"] == true {
            chat.take_back(&handed.queued);
        } else if event["terminal"] == true {
            chat.in_terminal(&handed.queued);
        } else if !handed.expects_echo {
            chat.unqueue(&handed.queued);
        } else {
            if handed.into_turn {
                chat.give(&handed.queued, ChatGiven::Step);
            }
            self.handed = Some(handed);
        }
    }
}

impl Agent for Copilot {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn runs<'a>(&'a self, facts: &'a ChatFacts) -> Option<(&'a str, Option<&'a str>)> {
        facts
            .model
            .as_deref()
            .map(|model| (model, self.tier.as_deref()))
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) -> Vec<String> {
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        let closed = match text(event, "k") {
            "hello" => self.hello(chat, event),
            "rewind" => self.rewind(chat),
            "history" => {
                self.history(chat, event);
                Vec::new()
            }
            "event" => {
                let at = event.get("at").and_then(Value::as_u64).unwrap_or(at);
                self.event(chat, event, at)
            }
            "picture" => {
                self.picture(chat, event);
                Vec::new()
            }
            "ask" if event.get("form").is_some() => {
                self.form(chat, event);
                Vec::new()
            }
            "ask" if event.get("plan").is_some() => {
                self.plan(chat, event);
                Vec::new()
            }
            "ask" => {
                self.ask(chat, event);
                Vec::new()
            }
            "tasks" => {
                chat.set_tasks(list(event, "rows").map(|row| ChatTask {
                    text: text(row, "title").to_owned(),
                    state: match text(row, "status") {
                        "done" | "completed" => TaskState::Done,
                        "in_progress" => TaskState::Working,
                        _ => TaskState::Pending,
                    },
                }));
                Vec::new()
            }
            "commands" => {
                let offered = list(event, "commands").filter_map(|row| {
                    let name = words(row, "name")?;
                    let opens = match name.as_str() {
                        "model" | "effort" => Some(ChatControl::Model),
                        "usage" | "context" => Some(ChatControl::Usage),
                        _ => None,
                    };
                    Some(ChatCommand {
                        name,
                        opens,
                        description: start_of(text(row, "description"), MOST_TARGET).to_owned(),
                        origin: words(row, "origin").unwrap_or_default(),
                        hint: words(row, "hint").unwrap_or_default(),
                        terminal: false,
                    })
                });
                chat.set_commands(offered.chain(["compact", "plan"].map(native_command)));
                Vec::new()
            }
            "did" => {
                self.did(chat, event);
                Vec::new()
            }
            "quota" => {
                let limits = crate::agents::copilot_limits(&event["quota"]);
                chat.change_facts(|facts| facts.limits = limits);
                Vec::new()
            }
            "credits" => {
                let credits = credits(event);
                chat.change_facts(|facts| facts.credits = credits);
                Vec::new()
            }
            _ => Vec::new(),
        };
        self.show(chat);
        closed
    }

    fn lost(&mut self, chat: &mut Chat) -> Vec<String> {
        self.linked = false;
        self.turn = None;
        self.compacting = None;
        self.now = None;
        if let Some(handed) = self.handed.take() {
            chat.return_unconfirmed(&handed.queued);
        }
        self.stopping = false;
        chat.take_back_all();
        self.helpers.clear();
        stop_open(chat);
        self.asked.clear();
        self.named.clear();
        let closed = chat.close_asks(|_| true);
        self.show(chat);
        closed
    }

    fn back(&mut self, _: &mut Chat) {}

    fn is_linked(&self) -> bool {
        self.linked
    }

    fn retry(&mut self) {
        self.held = false;
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, crate::text::Text> {
        Ok(
            if !literal && is_command(text) && plan_command(text).is_none() {
                Route::Command
            } else {
                Route::Message
            },
        )
    }

    fn has(&self, queued: &str) -> bool {
        self.handed.iter().any(|handed| handed.queued == queued)
    }

    fn decision(
        &mut self,
        chat: &mut Chat,
        ask: &str,
        answer: &ChatAnswer,
        by: Option<&ChatPerson>,
    ) -> Option<Value> {
        let asked = self.asked.get(ask)?;
        let refusal = match answer {
            ChatAnswer::Deny { text: Some(words) } if !words.trim().is_empty() => {
                Some(words.trim())
            }
            _ => None,
        };
        if let (Some(words), AskKind::Permission { .. } | AskKind::Plan { .. }) =
            (refusal, &asked.kind)
        {
            self.said = Some((words.to_owned(), by.cloned()));
        }
        Some(match (&asked.kind, answer) {
            (AskKind::Permission { .. }, ChatAnswer::Allow) => json!({"kind": "approve-once"}),
            (AskKind::Permission { commands }, ChatAnswer::Always) if !commands.is_empty() => {
                json!({
                    "kind": "approve-for-session",
                    "approval": {"kind": "commands", "commandIdentifiers": commands},
                })
            }
            (AskKind::Permission { .. }, ChatAnswer::Deny { .. }) => refusal.map_or_else(
                || json!({"kind": "reject"}),
                |words| json!({"kind": "reject", "feedback": words}),
            ),
            (AskKind::Form(form), answer) => return form.decision(chat, answer, by),
            (AskKind::Plan { actions }, ChatAnswer::Plan { choice }) => {
                let action = &actions.iter().find(|(offered, _)| offered == choice)?.1;
                let mut decision = json!({"approved": true, "selectedAction": action});
                if matches!(choice, PlanChoice::Alone | PlanChoice::Helpers) {
                    decision["autoApproveEdits"] = json!(true);
                }
                decision
            }
            (AskKind::Plan { .. }, ChatAnswer::Deny { .. }) => refusal.map_or_else(
                || json!({"approved": false}),
                |words| json!({"approved": false, "feedback": words}),
            ),
            _ => return None,
        })
    }

    fn answered(&mut self, chat: &mut Chat, ask: &str, decision: &Value) -> bool {
        let said = self.said.take();
        let Some(asked) = self.asked.remove(ask) else {
            return true;
        };
        chat.close_asks(|open| open.id == ask);
        if let Some((words, by)) = said {
            chat.push(crate::identity::now_ms(), person(&words, by));
        }
        let refused = text(decision, "kind") == "reject"
            || decision.get("approved").and_then(Value::as_bool) == Some(false)
            || matches!(text(decision, "action"), "decline" | "cancel");
        let given = match &asked.kind {
            AskKind::Form(form) if !refused => form.labels(&decision["content"]),
            _ => Vec::new(),
        };
        if let Some(item) = &asked.item {
            chat.change_tool(item, |tool| {
                if tool.state == ToolState::Asking {
                    tool.state = if refused {
                        ToolState::Denied
                    } else {
                        ToolState::Running
                    };
                }
                if let Some(ToolDetail::Question { answers, .. }) = &mut tool.detail
                    && !given.is_empty()
                {
                    *answers = given;
                }
            });
        }
        self.show(chat);
        true
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        if !self.linked
            || self.restoring
            || self.stopping
            || self.compacting.is_some()
            || self.held
            || self.handed.is_some()
            || !chat.asks().is_empty()
        {
            return Vec::new();
        }
        let Some(queued) = chat.queued().iter().find(|queued| !queued.terminal) else {
            return Vec::new();
        };
        if let Some(turn) = &self.turn
            && (turn.stopped
                || turn.refuses_messages
                || !queued.literal && is_command(&queued.said))
        {
            return Vec::new();
        }
        let into_turn = self.turn.is_some();
        self.sent += 1;
        let plan = if queued.literal {
            None
        } else {
            plan_command(&queued.said)
        };
        let text = plan.unwrap_or(&queued.said);
        let queued_id = queued.id.clone();
        let command_line = !queued.literal && plan.is_none() && is_command(text);
        // A native command can complete without producing a user.message event.
        let expects_echo = !command_line && (!text.is_empty() || !queued.pictured.is_empty());
        self.handed = Some(Handed {
            n: self.sent,
            queued: queued_id.clone(),
            text: text.to_owned(),
            by: queued.by.clone(),
            into_turn,
            expects_echo,
            uncertain: false,
        });
        if command_line {
            return vec![json!({"do": "command", "n": self.sent, "text": text.trim()})];
        }
        let mut command = json!({"do": "prompt", "n": self.sent, "text": text});
        if !queued.pictured.is_empty() {
            command["pictures"] = json!(queued.pictured);
        }
        if plan.is_some() {
            command["mode"] = json!("plan");
        }
        if into_turn {
            command["steer"] = json!(true);
        } else if expects_echo {
            chat.give(&queued_id, ChatGiven::Turn);
        }
        vec![command]
    }

    fn stop(&mut self, chat: &mut Chat) -> Stop {
        if !chat.asks().is_empty() {
            return Stop::Decisions(
                chat.asks()
                    .iter()
                    .filter_map(|ask| {
                        let refusal = match &self.asked.get(&ask.id)?.kind {
                            AskKind::Permission { .. } => json!({"kind": "reject"}),
                            AskKind::Form(_) => json!({"action": "cancel"}),
                            AskKind::Plan { .. } => json!({"approved": false}),
                        };
                        Some((ask.id.clone(), refusal))
                    })
                    .collect(),
            );
        }
        if self.stopping {
            return Stop::Nothing;
        }
        match &mut self.turn {
            Some(turn) => {
                self.stopping = true;
                turn.stopped = true;
                let back = self
                    .handed
                    .iter()
                    .filter(|handed| handed.into_turn)
                    .map(|handed| handed.n)
                    .collect::<Vec<_>>();
                Stop::Command(json!({"do": "stop", "back": back}))
            }
            None if self.compacting.is_some() => {
                self.stopping = true;
                Stop::Command(json!({"do": "stop", "back": []}))
            }
            None => Stop::Nothing,
        }
    }

    fn change(&mut self, line: &str) -> Option<Value> {
        let mut words = line.split_whitespace();
        let runs = match words.next()? {
            "/rename" => true,
            "/model" => words.any(|word| word.starts_with("--")),
            _ => false,
        };
        if !self.linked || self.restoring || !runs {
            return None;
        }
        self.sent += 1;
        self.changes.push_back(self.sent);
        if self.changes.len() > MOST_CHANGES {
            self.changes.pop_front();
        }
        Some(json!({"do": "change", "n": self.sent, "text": line}))
    }
}

pub(crate) fn tool_succeeded(data: &Value) -> bool {
    data["success"] == true
        && data["shellExecution"]["exitCode"]
            .as_i64()
            .is_none_or(|code| code == 0)
}

fn credits(event: &Value) -> Option<ChatCredits> {
    let amount = |key: &str| {
        event
            .get(key)
            .and_then(Value::as_f64)
            .filter(|amount| amount.is_finite() && *amount >= 0.0)
    };
    Some(ChatCredits::of(
        amount("used")?,
        amount("limit").filter(|limit| *limit > 0.0),
    ))
}

fn plan_choice(action: &str) -> Option<PlanChoice> {
    match action {
        "interactive" => Some(PlanChoice::Go),
        "autopilot" => Some(PlanChoice::Alone),
        "autopilot_fleet" => Some(PlanChoice::Helpers),
        "exit_only" => Some(PlanChoice::Leave),
        _ => None,
    }
}

fn permissions(mode: &str) -> Option<ChatMode> {
    Some(match mode {
        "manual" => ChatMode::Ask,
        "assisted" => ChatMode::Auto,
        "allow-all" => ChatMode::Unrestricted,
        _ => return None,
    })
}

fn context(usage: &Value) -> Option<ChatContext> {
    Some(ChatContext::of(
        usage.get("currentTokens")?.as_u64()?,
        usage
            .get("tokenLimit")?
            .as_u64()
            .filter(|limit| *limit > 0)?,
    ))
}

fn described(data: &Value, places: &Places) -> ChatTool {
    let name = text(data, "toolName");
    let arguments = &data["arguments"];
    let server = words(data, "mcpServerDisplayName").or_else(|| words(data, "mcpServerName"));
    let file = || places.file(text(arguments, "path"));
    let mut picture_target = String::new();
    let (kind, target, detail) = match name {
        _ if server.is_some() || !text(data, "mcpToolName").is_empty() => {
            let tool = words(data, "mcpToolName")
                .unwrap_or_else(|| start_of(name, MOST_TARGET).to_owned());
            let detail = mcp(server.as_deref().unwrap_or_default(), &tool, arguments);
            (ToolKind::Other, tool, Some(detail))
        }
        "bash" | "powershell" => {
            let command = text(arguments, "command");
            (
                ToolKind::Command,
                command.to_owned(),
                Some(ToolDetail::Command {
                    command: start_of(command, MOST_OUTPUT).to_owned(),
                    output: String::new(),
                    background: false,
                }),
            )
        }
        "view" => (ToolKind::Read, file(), None),
        "glob" | "grep" | "rg" => (
            ToolKind::Search,
            text(arguments, "pattern").to_owned(),
            None,
        ),
        "edit" => (
            ToolKind::Edit,
            file(),
            change_of(
                text(arguments, "old_str"),
                text(arguments, "new_str"),
                text(arguments, "path"),
            ),
        ),
        "create" => (
            ToolKind::Write,
            file(),
            Some(
                diff::written(text(arguments, "file_text"))
                    .detail(text(arguments, "path").to_owned()),
            ),
        ),
        "apply_patch" => {
            let patch = arguments.as_str().unwrap_or_default();
            let kind = if patch.contains("*** Add File:") {
                ToolKind::Write
            } else {
                ToolKind::Edit
            };
            let (names, images) = patched(patch, places);
            picture_target = images;
            (kind, names, None)
        }
        "web_fetch" => (ToolKind::Web, text(arguments, "url").to_owned(), None),
        "web_search" => (ToolKind::Web, text(arguments, "query").to_owned(), None),
        "task" => (
            ToolKind::Agent,
            words(arguments, "description")
                .or_else(|| words(arguments, "prompt"))
                .unwrap_or_default(),
            Some(ToolDetail::Agent {
                name: start_of(text(arguments, "agent_type"), MOST_TARGET).to_owned(),
                steps: 0,
                doing: None,
                said: String::new(),
                children: Vec::new(),
            }),
        ),
        "ask_user" => (
            ToolKind::Question,
            text(arguments, "message").to_owned(),
            Form::copilot(arguments).map(|(questions, _)| ToolDetail::Question {
                questions,
                answers: Vec::new(),
            }),
        ),
        "exit_plan_mode" => (
            ToolKind::Plan,
            String::new(),
            Some(text(arguments, "summary"))
                .filter(|summary| !summary.trim().is_empty())
                .map(|summary| ToolDetail::Plan {
                    text: start_of(summary, MOST_TEXT).to_owned(),
                }),
        ),
        "sql" => (
            ToolKind::Other,
            text(arguments, "description").to_owned(),
            None,
        ),
        "skill" => (
            ToolKind::Skill,
            words(arguments, "skill")
                .or_else(|| words(arguments, "uri"))
                .unwrap_or_else(|| text(data, "toolTitle").to_owned()),
            None,
        ),
        DRAWS => (
            ToolKind::Other,
            words(arguments, "prompt").unwrap_or_else(|| text(data, "toolTitle").to_owned()),
            None,
        ),
        _ => (ToolKind::Other, text(data, "toolTitle").to_owned(), None),
    };
    if name != "apply_patch" && matches!(kind, ToolKind::Read | ToolKind::Edit | ToolKind::Write) {
        picture_target = pictures::target([text(arguments, "path")]);
    }
    ChatTool {
        name: start_of(name, MOST_TARGET).to_owned(),
        kind,
        state: ToolState::Running,
        target: start_of(&target, MOST_TARGET).to_owned(),
        detail,
        pictures: Vec::new(),
        picture_target,
    }
}

fn patched(patch: &str, places: &Places) -> (String, String) {
    let mut targets = Vec::new();
    let mut written = Vec::new();
    for line in patch.lines() {
        if let Some(path) = line
            .strip_prefix("*** Update File: ")
            .or_else(|| line.strip_prefix("*** Add File: "))
        {
            targets.push(places.file(path));
            written.push(path);
        } else if let Some(path) = line.strip_prefix("*** Delete File: ") {
            targets.push(places.file(path));
        }
    }
    (targets.join(", "), pictures::target(written))
}

fn saved_pictures(data: &Value, drew: bool) -> Option<String> {
    let mut files = pictures::target(list(data, "pictureFiles").filter_map(Value::as_str));
    if drew && files.is_empty() {
        files = pictures::target(
            text(&data["result"], "content")
                .lines()
                .filter_map(|line| line.strip_prefix("saved_to:").map(str::trim)),
        );
    }
    (!files.is_empty()).then_some(files)
}

fn is_picture(attached: &Value) -> bool {
    let path = text(attached, "path").to_ascii_lowercase();
    attached.get(pictures::KEY).is_some()
        || text(attached, "type") == "file"
            && [".png", ".jpg", ".jpeg", ".gif", ".webp"]
                .iter()
                .any(|kind| path.ends_with(kind))
}

fn change(given: &str, path: &str) -> Option<ToolDetail> {
    let mut files = Vec::new();
    let mut current_path = None;
    let mut current = diff::Change::default();
    let mut in_hunk = false;
    for line in given.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if !current.lines.is_empty() {
                files.push(std::mem::take(&mut current).file(current_path.unwrap_or(path)));
                if files.len() == diff::MOST_FILES {
                    break;
                }
            }
            in_hunk = false;
            current_path = rest
                .split_once(" b")
                .map(|(_, b)| b)
                .filter(|b| b.starts_with('/'));
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk {
            current.hunk_line(line);
        } else if let Some(file) = line.strip_prefix("+++ b")
            && file.starts_with('/')
        {
            current_path = Some(file);
        } else if let Some(file) = line.strip_prefix("+++ ")
            && file != "/dev/null"
        {
            current_path = Some(file);
        } else if let Some(file) = line.strip_prefix("--- a")
            && file.starts_with('/')
            && current_path.is_none()
        {
            current_path = Some(file);
        }
    }
    if !current.lines.is_empty() {
        files.push(current.file(current_path.unwrap_or(path)));
    }
    if files.len() == 1 && !path.is_empty() {
        files[0].path = start_of(path, MOST_TARGET).to_owned();
    }
    diff::detail_many(files)
}

fn change_of(old: &str, new: &str, path: &str) -> Option<ToolDetail> {
    if old.is_empty() && new.is_empty() {
        return None;
    }
    Some(diff::between(old, new).detail(path.to_owned()))
}
