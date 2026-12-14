use std::{
    collections::{HashMap, VecDeque},
    path::Path,
};

use serde_json::{Map, Value, json};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatAsk, ChatBody, ChatChild, ChatContext, ChatFacts,
    ChatGiven, ChatMode, ChatNote, ChatNow, ChatPerson, ChatPicture, ChatTask, ChatTool,
    MOST_OUTPUT, MOST_QUESTIONS, MOST_TARGET, MOST_TEXT, PlanChoice, TaskState, ToolDetail,
    ToolKind, ToolState, TurnEnd,
    agent::{
        Agent, Places, Stop, answer, ask_name, list, mcp, mcp_text, native_command, person,
        pictured, plan_command, question, reasoning, remember, retract, show_state, sources,
        stop_open, text, visible_content, words, writing,
    },
    diff, pictures,
    state::{Chat, ends_of, joined, start_of},
};

pub(super) const DELEGATION: &str = "collabAgentToolCall";
const HISTORY: usize = 20;
const IMPLEMENT: &str = "Implement the plan.";
const MOST_THREADS: usize = 64;
const MOST_CHILDREN: usize = 16;

#[derive(Default)]
pub(super) struct Codex {
    linked: bool,
    thread: Option<String>,
    previous_thread: Option<String>,
    follows: Follows,
    passed: VecDeque<String>,
    // A thread/read reply can arrive after a newer top-level thread started.
    observed: u64,
    selected: Option<u64>,
    turn: Option<Turn>,
    last_ended: Option<String>,
    reverted_turns: VecDeque<String>,
    items: HashMap<String, String>,
    reverted_by: HashMap<String, ChatPerson>,
    summary_part: Option<(String, u64)>,
    children: VecDeque<(String, Child)>,
    asked: HashMap<String, Asked>,
    calls: VecDeque<Value>,
    handed: VecDeque<Handed>,
    sent: u64,
    said: Option<(String, Option<ChatPerson>)>,
    implement: bool,
    default_mode: Option<(String, Option<String>)>,
    plan_mode: Option<Value>,
    plan: Option<String>,
    stopped: Vec<String>,
    now: Option<ChatNow>,
    held: bool,
}

#[derive(Default)]
struct Child {
    name: String,
    model: String,
    state: Option<ToolState>,
    text: String,
}

impl Child {
    fn update(&mut self, state: ToolState) {
        if state.is_open() && self.state != Some(state) {
            self.text.clear();
        }
        self.state = Some(state);
    }

    fn shown(&self, id: &str) -> Option<ChatChild> {
        Some(ChatChild {
            id: id.to_owned(),
            name: self.name.clone(),
            model: self.model.clone(),
            state: self.state?,
            text: self.text.clone(),
        })
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Follows {
    #[default]
    No,
    Asked,
    RetryAfterReply,
    Yes,
}

#[derive(Default)]
struct Turn {
    id: Option<String>,
    root: Option<String>,
    review: bool,
    stopped: bool,
    refuses_messages: bool,
    pause: Option<Pause>,
}

enum Pause {
    Sleep(String),
    Retry,
}

impl Turn {
    // For an inline review, Codex starts a worker under the review turn. Only
    // the worker ID can interrupt it, but the review ID reports completion.
    fn identify(&mut self, turn: &Value) {
        self.id = words(turn, "id");
        if let Some(root) = words(turn, "rootTurnId") {
            self.root = Some(root).filter(|root| Some(root) != self.id.as_ref());
        }
    }

    // A pause changes only the live indicator. Other tools can finish in
    // parallel, and a delayed wake-up must not clear a newer wait.
    fn observe_pause(&mut self, method: &str, params: &Value) {
        match method {
            "error" if params["willRetry"] == true => self.pause = Some(Pause::Retry),
            "item/started" if text(&params["item"], "type") == "sleep" => {
                let id = text(&params["item"], "id");
                if !id.is_empty() && id.len() <= MOST_TARGET {
                    self.pause = Some(Pause::Sleep(id.to_owned()));
                }
            }
            "item/completed" => {
                let item = &params["item"];
                if matches!(&self.pause, Some(Pause::Sleep(id)) if id == text(item, "id"))
                    || text(item, "type") == "agentMessage"
                {
                    self.pause = None;
                }
            }
            "item/started"
            | "item/agentMessage/delta"
            | "item/plan/delta"
            | "item/reasoning/summaryTextDelta"
            | "turn/plan/updated" => self.pause = None,
            _ => {}
        }
    }

    fn finishes_review(&self, id: &str) -> bool {
        self.review && self.root.as_deref() == Some(id)
    }
}

struct Asked {
    kind: AskKind,
    item: String,
    offer: Option<Value>,
    questions: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AskKind {
    Command,
    Change,
    Question,
    Plan,
}

struct Handed {
    n: u64,
    queued: Option<String>,
    text: String,
    by: Option<ChatPerson>,
    steering: Option<String>,
}

impl Codex {
    pub(super) const NAME: &'static str = "codex";

    fn show(&self, chat: &mut Chat) {
        chat.count_background_commands();
        let now = match self.turn.as_ref().and_then(|turn| turn.pause.as_ref()) {
            Some(Pause::Sleep(_)) => Some(ChatNow::Waiting),
            Some(Pause::Retry) => Some(ChatNow::Retrying),
            None => self.now.clone(),
        };
        show_state(chat, self.linked, self.turn.is_some(), now);
    }

    fn call(&mut self, tag: &str, method: &str, params: &Value) {
        self.calls
            .push_back(json!({"do": "call", "tag": tag, "m": method, "p": params}));
    }

    fn hello(&mut self, chat: &mut Chat) -> Vec<String> {
        let closed = chat.close_asks(|_| true);
        chat.reset();
        *self = Self {
            linked: true,
            previous_thread: self.thread.take().or_else(|| self.previous_thread.take()),
            ..Self::default()
        };
        chat.change_facts(|facts| {
            *facts = ChatFacts {
                agent: Some(Self::NAME.to_owned()),
                ..ChatFacts::default()
            };
        });
        chat.set_commands(["compact", "plan"].map(native_command));
        self.call("modes", "collaborationMode/list", &json!({}));
        self.call("limits", "account/rateLimits/read", &Value::Null);
        self.call("loaded", "thread/loaded/list", &json!({}));
        closed
    }

    fn reply(&mut self, chat: &mut Chat, event: &Value) {
        let (tag, name) = text(event, "tag")
            .split_once(':')
            .unwrap_or_else(|| (text(event, "tag"), ""));
        let result = event.get("r").filter(|result| !result.is_null());
        match (tag, result) {
            ("limits", Some(result)) => limits(chat, result),
            ("modes", Some(result)) => {
                self.plan_mode = list(result, "data")
                    .find(|mask| text(mask, "mode") == "plan")
                    .cloned();
            }
            ("plan", Some(_)) => {
                let n = name.parse::<u64>().ok();
                if let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n)
                    && let Some(handed) = self.handed.remove(index)
                    && let Some(queued) = &handed.queued
                {
                    chat.unqueue(queued);
                }
            }
            ("loaded", Some(result)) if self.thread.is_none() => {
                let loaded = list(result, "data")
                    .filter_map(Value::as_str)
                    .take(8)
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                for thread in loaded {
                    self.call(
                        "read",
                        "thread/read",
                        &json!({"threadId": thread, "includeTurns": false}),
                    );
                }
            }
            ("read", Some(result)) => {
                if let Some(thread) = result.get("thread") {
                    // Initial loaded threads share priority zero. Live observations
                    // take precedence, even if their metadata arrives out of order.
                    self.consider(chat, thread, name.parse().unwrap_or_default());
                }
            }
            ("follow", result) if self.thread.as_deref() == Some(name) => match result {
                Some(result) => {
                    self.follows = Follows::Yes;
                    if let Some(thread) = result.get("thread") {
                        describe(chat, thread);
                        // Joining mid-turn does not replay turn/started.
                        if text(&thread["status"], "type") == "active" && self.last_ended.is_none()
                        {
                            self.turn.get_or_insert_default();
                        }
                    }
                    settings(chat, result);
                    self.saw_settings(result);
                    // Live events may already have delivered part of this page.
                    self.request_history(chat, name);
                }
                None => {
                    let retry = self.follows == Follows::RetryAfterReply;
                    self.follows = Follows::No;
                    if retry {
                        self.follow();
                    }
                }
            },
            ("history", result) if chat.destination() == name => {
                let by = std::mem::take(&mut self.reverted_by);
                if let Some(result) = result {
                    self.history(chat, result, by);
                }
            }
            ("prompt" | "plan" | "compact", None) => self.refused(chat, name, event),
            ("compact", Some(_)) => self.compacts(chat, name, event),
            ("steer", result) => self.steered(chat, name, result.is_some()),
            ("background", Some(result)) if self.thread.as_deref() == Some(name) => {
                let ended = std::mem::take(&mut self.stopped);
                let Some(thread) = self.thread.clone() else {
                    return;
                };
                for process in list(result, "data")
                    .filter(|process| ended.iter().any(|item| item == text(process, "itemId")))
                    .filter_map(|process| words(process, "processId"))
                {
                    self.call(
                        "end",
                        "thread/backgroundTerminals/terminate",
                        &json!({"threadId": thread, "processId": process}),
                    );
                }
            }
            _ => {}
        }
    }

    fn compacts(&mut self, chat: &mut Chat, n: &str, event: &Value) {
        let n = n.parse::<u64>().ok();
        if let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n)
            && let Some(handed) = self.handed.remove(index)
        {
            let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
            let body = person(&handed.text, handed.by);
            match handed.queued {
                Some(queued) => chat.read_queued(queued, at, body),
                None => {
                    chat.push(at, body);
                }
            }
        }
    }

    fn refused(&mut self, chat: &mut Chat, n: &str, event: &Value) {
        let n = n.parse::<u64>().ok();
        let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n) else {
            return;
        };
        let reason = event
            .pointer("/e/message")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(handed) = self.handed.remove(index) else {
            return;
        };
        let queued = handed
            .queued
            .or_else(|| chat.queue(handed.text, handed.by, Vec::new()));
        if let Some(queued) = queued {
            chat.refuse(&queued, Some(start_of(reason, MOST_TARGET).to_owned()));
            self.held = true;
        }
    }

    fn steered(&mut self, chat: &mut Chat, n: &str, accepted: bool) {
        let n = n.parse::<u64>().ok();
        let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n) else {
            return;
        };
        let Some(expected) = self.handed[index].steering.take() else {
            return;
        };
        // The target turn can finish before the server acknowledges the steer.
        let target = self
            .turn
            .as_mut()
            .filter(|turn| turn.id.as_ref() == Some(&expected));
        if accepted && target.is_some() {
            if let Some(queued) = &self.handed[index].queued {
                chat.give(queued, ChatGiven::Step);
            }
            return;
        }
        if let Some(handed) = self.handed.remove(index) {
            if accepted {
                if let Some(queued) = handed.queued {
                    chat.unqueue(&queued);
                }
            } else if let Some(turn) = target {
                turn.refuses_messages = true;
            }
        }
    }

    fn steer(&mut self, chat: &Chat) -> Option<Value> {
        let turn = self
            .turn
            .as_ref()
            .filter(|turn| !turn.stopped && !turn.refuses_messages)?
            .id
            .clone()?;
        let thread = self.thread.clone()?;
        if self.said.is_some() {
            return None;
        }
        let queued = chat
            .queued()
            .iter()
            .find(|queued| !queued.terminal)
            .filter(|queued| queued.literal || !queued.said.trim_start().starts_with(['/', '!']))?;
        self.sent += 1;
        self.handed.push_back(Handed {
            n: self.sent,
            queued: Some(queued.id.clone()),
            text: queued.said.clone(),
            by: queued.by.clone(),
            steering: Some(turn.clone()),
        });
        Some(json!({
            "do": "call",
            "tag": format!("steer:{}", self.sent),
            "m": "turn/steer",
            "p": {
                "threadId": thread,
                "expectedTurnId": turn,
                "input": input(&queued.said, &queued.pictured),
            },
        }))
    }

    fn consider(&mut self, chat: &mut Chat, thread: &Value, order: u64) {
        let id = text(thread, "id");
        if id.is_empty() {
            return;
        }
        if self
            .thread
            .as_deref()
            .is_some_and(|parent| text(thread, "parentThreadId") == parent)
            && id.len() <= MOST_TARGET
        {
            let child = self.child(id);
            if let Some(name) =
                words(thread, "agentNickname").or_else(|| words(thread, "agentRole"))
            {
                child.name = name;
            }
            if let Some(model) = words(thread, "model") {
                child.model = model;
            }
            if let Some(shown) = child.shown(id) {
                refresh_children(chat, &[shown]);
            }
        }
        if thread.get("ephemeral").and_then(Value::as_bool) != Some(false)
            || thread
                .get("parentThreadId")
                .is_some_and(|parent| !parent.is_null())
            || thread.pointer("/source/subAgent").is_some()
        {
            self.pass(id);
            return;
        }
        self.passed.retain(|passed| passed != id);
        if self.selected.is_some_and(|selected| order <= selected) {
            return;
        }
        self.selected = Some(order);
        if self
            .previous_thread
            .take()
            .is_some_and(|previous| previous != id)
        {
            chat.return_pending();
        }
        if self.thread.as_deref() != Some(id) {
            if let Some(before) = self.thread.replace(id.to_owned()) {
                self.reset_transcript(chat, &before);
                self.reverted_turns.clear();
                self.reverted_by.clear();
                self.default_mode = None;
                chat.change_facts(|facts| {
                    *facts = ChatFacts {
                        agent: facts.agent.take(),
                        limits: std::mem::take(&mut facts.limits),
                        ..ChatFacts::default()
                    };
                });
                self.call("left", "thread/unsubscribe", &json!({"threadId": before}));
            }
            self.follows = Follows::No;
        }
        describe(chat, thread);
        self.follow();
    }

    fn pass(&mut self, thread: &str) {
        if self.passed.iter().any(|passed| passed == thread) {
            return;
        }
        if self.passed.len() >= MOST_THREADS {
            self.passed.pop_front();
        }
        self.passed.push_back(thread.to_owned());
    }

    fn look(&mut self, thread: &str) {
        if thread.is_empty() || self.passed.iter().any(|passed| passed == thread) {
            return;
        }
        self.pass(thread);
        self.observed += 1;
        self.call(
            &format!("read:{}", self.observed),
            "thread/read",
            &json!({"threadId": thread, "includeTurns": false}),
        );
    }

    // Only Kodosi knows which participant sent a prompt. Carry the names
    // across the history request by provider item ID, without keeping text.
    fn keep_senders(&mut self, chat: &Chat) {
        let senders = chat
            .items()
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Person { by: Some(by), .. } => Some((&item.id, by)),
                _ => None,
            })
            .collect::<HashMap<_, _>>();
        for (provider, shown) in &self.items {
            if self.reverted_by.len() >= super::MOST_ITEMS {
                break;
            }
            if let Some(&by) = senders.get(shown) {
                self.reverted_by.insert(provider.clone(), by.clone());
            }
        }
    }

    fn reset_transcript(&mut self, chat: &mut Chat, before: &str) {
        self.calls
            .retain(|call| text(&call["p"], "threadId") != before);
        chat.return_pending();
        chat.reset();
        self.turn = None;
        self.items.clear();
        self.last_ended = None;
        self.children.clear();
        self.summary_part = None;
        self.asked.clear();
        self.handed.clear();
        self.stopped.clear();
        self.said = None;
        self.implement = false;
        self.plan = None;
        self.now = None;
        self.held = false;
    }

    // Codex can announce a new thread before its first turn is on disk.
    // If activity changes while resume is pending, keep that signal until
    // the reply. A successful resume already requests the missed history.
    fn activity_changed(&mut self) {
        match self.follows {
            Follows::No => self.follow(),
            Follows::Asked => self.follows = Follows::RetryAfterReply,
            Follows::RetryAfterReply | Follows::Yes => {}
        }
    }

    fn follow(&mut self) {
        let (Follows::No, Some(thread)) = (self.follows, self.thread.clone()) else {
            return;
        };
        self.follows = Follows::Asked;
        self.call(
            &format!("follow:{thread}"),
            "thread/resume",
            &json!({"threadId": thread, "excludeTurns": true}),
        );
    }

    fn plan_settings(&self, chat: &Chat) -> Option<Value> {
        let facts = chat.facts();
        let mask = self.plan_mode.as_ref();
        let model = mask
            .and_then(|mask| words(mask, "model"))
            .or_else(|| facts.model.clone())?;
        let effort = mask
            .and_then(|mask| mask.get("reasoning_effort"))
            .cloned()
            .unwrap_or_else(|| json!(facts.effort));
        Some(json!({
            "mode": "plan",
            "settings": {"model": model, "reasoning_effort": effort, "developer_instructions": null},
        }))
    }

    fn saw_settings(&mut self, settings: &Value) {
        if text(&settings["collaborationMode"], "mode") == "plan" {
            return;
        }
        if let Some(model) = words(settings, "model") {
            let effort = words(settings, "effort").or_else(|| words(settings, "reasoningEffort"));
            self.default_mode = Some((model, effort));
        }
    }

    fn is_ours(&self, params: &Value) -> bool {
        self.thread
            .as_deref()
            .is_some_and(|thread| text(params, "threadId") == thread)
    }

    fn accepts_turn(&self, id: &str) -> bool {
        id.is_empty()
            || (self.last_ended.as_deref() != Some(id)
                && !self.reverted_turns.iter().any(|turn| turn == id)
                && self
                    .turn
                    .as_ref()
                    .and_then(|turn| turn.id.as_deref())
                    .is_none_or(|current| current == id))
    }

    fn background_completion(&self, chat: &Chat, item: &Value) -> bool {
        match text(item, "type") {
            "subAgentActivity" => self
                .children
                .iter()
                .any(|(id, _)| id == text(item, "agentThreadId")),
            "commandExecution" => self
                .items
                .get(text(item, "id"))
                .and_then(|id| chat.tool(id))
                .is_some_and(|tool| {
                    tool.in_background()
                        || (tool.state == ToolState::Stopped && tool.kind == ToolKind::Command)
                }),
            DELEGATION => self
                .items
                .get(text(item, "id"))
                .and_then(|id| chat.tool(id))
                .is_some_and(|tool| matches!(tool.detail, Some(ToolDetail::Agent { .. }))),
            _ => false,
        }
    }

    fn note(&mut self, chat: &mut Chat, event: &Value, at: u64) -> Vec<String> {
        let params = event.get("p").unwrap_or(&Value::Null);
        let method = text(event, "m");
        let ours = self.is_ours(params);
        let turn_id = text(params, "turnId");
        let current = self.accepts_turn(turn_id);
        match method {
            "thread/started" => {
                if let Some(thread) = params.get("thread") {
                    self.observed += 1;
                    self.consider(chat, thread, self.observed);
                }
            }
            "account/rateLimits/updated" => limits(chat, params),
            "thread/status/changed" if !ours => {
                if text(&params["status"], "type") == "active" {
                    self.look(text(params, "threadId"));
                }
            }
            // When the terminal resumes a thread, other clients only get `thread/goal/cleared`.
            "thread/goal/cleared" if !ours => self.look(text(params, "threadId")),
            _ if !ours => {}
            "thread/reverted" => {
                // Editing an earlier prompt replaces history under the same thread ID.
                // Codex already restored its settings and kept the subscription.
                let thread = text(params, "threadId");
                if let Some(turn) = self.turn.take() {
                    self.reverted_turns.extend(turn.id);
                    self.reverted_turns.extend(turn.root);
                }
                self.reverted_turns.extend(self.last_ended.take());
                self.reverted_turns.retain_back(HISTORY);
                self.keep_senders(chat);
                self.reset_transcript(chat, thread);
                chat.change_facts(|facts| facts.context = None);
                chat.push(
                    at,
                    ChatBody::Note {
                        note: ChatNote::Reverted,
                    },
                );
                self.request_history(chat, thread);
            }
            "thread/status/changed" => match text(&params["status"], "type") {
                "active" => {
                    if self.turn.is_none() || self.follows == Follows::No {
                        self.activity_changed();
                    }
                    self.turn.get_or_insert_default();
                }
                // A short first turn can finish before the observer attaches.
                "idle" if self.follows != Follows::Yes && self.turn.take().is_some() => {
                    self.activity_changed();
                }
                _ if self.follows != Follows::Yes => self.turn = None,
                _ => {}
            },
            "turn/started" => {
                let mut active = Turn::default();
                active.identify(&params["turn"]);
                if let Some(root) = &active.root {
                    active.review = self.turn.as_ref().is_some_and(|previous| {
                        previous.review && previous.id.as_ref() == Some(root)
                    });
                }
                self.turn = Some(active);
                self.now = None;
                self.summary_part = None;
                self.held = false;
                self.plan = None;
                return self.close_plan(chat);
            }
            "turn/completed" => {
                let turn = &params["turn"];
                let id = text(turn, "id");
                if !self.accepts_turn(id)
                    && !self
                        .turn
                        .as_ref()
                        .is_some_and(|active| active.finishes_review(id))
                {
                    return Vec::new();
                }
                self.last_ended = words(turn, "id");
                self.completed_items(chat, turn, at);
                let closed = self.end_turn(chat, turn, at);
                let (steering, handed) = std::mem::take(&mut self.handed)
                    .into_iter()
                    .partition(|handed| handed.steering.is_some());
                self.handed = steering;
                for handed in handed {
                    if let Some(queued) = handed.queued {
                        chat.unqueue(&queued);
                    }
                }
                self.offer_plan(chat, turn);
                return closed;
            }
            "turn/plan/updated" if current => {
                chat.set_tasks(list(params, "plan").map(|step| ChatTask {
                    text: text(step, "step").to_owned(),
                    state: match text(step, "status") {
                        "completed" => TaskState::Done,
                        "inProgress" => TaskState::Working,
                        _ => TaskState::Pending,
                    },
                }))
            }
            "item/started" | "item/completed"
                if text(&params["item"], "type") == "exitedReviewMode" =>
            {
                // On reconnect we may only have seen the worker in history.
                // The following agentMessage is the user-facing result, including on cancellation.
                if let Some(active) = &mut self.turn
                    && active.root.as_deref() == Some(turn_id)
                {
                    active.review = true;
                }
            }
            "item/started" if current => {
                if let Some(turn) = words(params, "turnId") {
                    let active = self.turn.get_or_insert_default();
                    active.id = Some(turn);
                    if text(&params["item"], "type") == "enteredReviewMode" {
                        active.review = true;
                    }
                }
                self.item(chat, &params["item"], at, false);
            }
            "item/completed"
                if current
                    || (text(&params["item"], "type") == "agentMessage"
                        && self
                            .turn
                            .as_ref()
                            .is_some_and(|turn| turn.finishes_review(turn_id)))
                    || (!self.reverted_turns.iter().any(|turn| turn == turn_id)
                        && self.background_completion(chat, &params["item"])) =>
            {
                self.item(chat, &params["item"], at, true)
            }
            "item/reasoning/summaryTextDelta" if current => self.summary_delta(chat, params, at),
            "item/fileChange/patchUpdated" if current => {
                let id = text(params, "itemId");
                if id.is_empty() || id.len() > MOST_TARGET {
                    return Vec::new();
                }
                let known = self.items.get(id);
                // Keep the exact proposal the user is being asked to approve.
                if known.is_none_or(|row| {
                    chat.tool(row).is_some_and(|tool| {
                        tool.state == ToolState::Running
                            && matches!(tool.kind, ToolKind::Edit | ToolKind::Write)
                    })
                }) && let Some(tool) = change(params, &Places::of(chat))
                {
                    let body = ChatBody::Tool {
                        tool: Box::new(tool),
                    };
                    if let Some(row) = known {
                        chat.put(row, body);
                    } else {
                        let row = chat.push(at, body);
                        remember(&mut self.items, chat, id, row);
                    }
                }
            }
            "item/mcpToolCall/progress" => {
                if let Some(id) = self.items.get(text(params, "itemId")) {
                    chat.mcp_progress(id, text(params, "message"));
                }
            }
            // A command can keep running beyond its turn. Reply and plan text
            // must stay with the active turn, even while a plan awaits approval.
            "item/agentMessage/delta"
                if current
                    || self
                        .turn
                        .as_ref()
                        .is_some_and(|turn| turn.finishes_review(turn_id)) =>
            {
                self.piece(chat, method, params, at)
            }
            "item/plan/delta" if current => self.piece(chat, method, params, at),
            "item/commandExecution/outputDelta" => self.piece(chat, method, params, at),
            "serverRequest/resolved" => {
                let Some(ask) = ask_name(&params["requestId"]) else {
                    return Vec::new();
                };
                if let Some(asked) = self.asked.remove(&ask) {
                    let answered = match asked.kind {
                        AskKind::Question
                            if self.turn.as_ref().is_some_and(|turn| turn.stopped) =>
                        {
                            ToolState::Stopped
                        }
                        AskKind::Question | AskKind::Plan => ToolState::Done,
                        AskKind::Command | AskKind::Change => ToolState::Running,
                    };
                    chat.change_tool(&asked.item, |tool| {
                        if tool.state == ToolState::Asking {
                            tool.state = answered;
                        }
                    });
                }
                return chat.close_asks(|open| open.id == ask);
            }
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                if let (Some(tokens), Some(window)) = (
                    usage.pointer("/last/totalTokens").and_then(Value::as_u64),
                    usage.get("modelContextWindow").and_then(Value::as_u64),
                ) {
                    chat.change_facts(|facts| {
                        facts.context = Some(ChatContext::of(tokens, window));
                    });
                }
            }
            "thread/settings/updated" => {
                settings(chat, &params["threadSettings"]);
                self.saw_settings(&params["threadSettings"]);
            }
            _ => {}
        }
        // The first item can identify the turn before its start is observed.
        if ours
            && let Some(turn) = &mut self.turn
            && (turn.pause.is_some() || matches!(method, "error" | "item/started"))
            && turn.id.as_deref() == Some(text(params, "turnId"))
        {
            turn.observe_pause(method, params);
        }
        Vec::new()
    }

    // A turn summary normally contains just the answer. A fuller page can
    // fill holes between live rows and finish tools that missed their result.
    fn completed_items(&mut self, chat: &mut Chat, turn: &Value, at: u64) {
        let mut missing = Vec::new();
        for item in list(turn, "items") {
            let kind = text(item, "type");
            let Some(shown) = self.items.get(text(item, "id")) else {
                // Queued prompts and compaction notices have their own lifetimes.
                if !matches!(
                    kind,
                    "userMessage" | "contextCompaction" | "subAgentActivity"
                ) {
                    missing.push(item);
                }
                continue;
            };
            let finish = matches!(kind, "agentMessage" | "reasoning" | "plan")
                || (text(item, "status") != "inProgress"
                    && chat.tool(shown).is_some_and(|tool| tool.state.is_open()));
            if !missing.is_empty() && chat.body(shown).is_some() {
                let mut prior = Self::default();
                let rows = missing.drain(..);
                chat.restore_history(|history| {
                    history.before(shown);
                    for row in rows {
                        prior.item(&mut history.chat, row, at, true);
                    }
                });
                if prior.plan.is_some() {
                    self.plan = prior.plan.take();
                }
                self.adopt_history(chat, prior);
            }
            // Replaying a finished tool can duplicate pictures or overwrite
            // more detailed output with a summary.
            if finish {
                self.item(chat, item, at, true);
            }
        }
        for item in missing {
            self.item(chat, item, at, true);
        }
    }

    fn message(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        let moderation = &item["moderation"];
        let visible = match text(&moderation["display"], "mode") {
            "show" => true,
            "" => moderation["moderated"] != true,
            _ => false,
        };
        // An explicitly empty completion retracts a draft. A missing text
        // field leaves the streamed text in place.
        if !visible || (done && item["text"] == "") {
            retract(&mut self.items, chat, id);
        } else if let Some(shown) = self.items.get(id) {
            if !done || !matches!(chat.body(shown), Some(ChatBody::Text { live: true, .. })) {
                return;
            }
            if let Some(words) = item["text"].as_str() {
                chat.put(shown, answer(words, false));
            } else {
                chat.finish_text(shown);
            }
        } else {
            let words = text(item, "text");
            // Codex starts with an empty item. The first delta creates the row.
            if words.is_empty() {
                return;
            }
            let shown = chat.push(at, answer(words, !done));
            remember(&mut self.items, chat, id, shown);
        }
        if done && self.now == Some(ChatNow::Writing) && !writing(chat) {
            self.now = None;
        }
    }

    // Joining an active thread can miss both start events. Only an accepted
    // foreground stream identifies the turn. Old commands may still be writing.
    fn identify_stream(&mut self, params: &Value) {
        if let Some(turn) = &mut self.turn
            && turn.id.is_none()
        {
            turn.id = words(params, "turnId");
        }
    }

    fn piece(&mut self, chat: &mut Chat, method: &str, params: &Value, at: u64) {
        let id = text(params, "itemId");
        let more = text(params, "delta");
        if id.is_empty() || id.len() > MOST_TARGET || more.is_empty() {
            return;
        }
        let item = self.items.get(id);
        match (method, item) {
            ("item/agentMessage/delta", Some(shown))
                if matches!(chat.body(shown), Some(ChatBody::Text { live: true, .. })) =>
            {
                chat.write(shown, more);
                self.now = Some(ChatNow::Writing);
            }
            ("item/plan/delta", Some(item)) => chat.write_tool(item, ToolKind::Plan, more),
            ("item/agentMessage/delta", None) if self.turn.is_some() => {
                self.identify_stream(params);
                let shown = chat.push(at, answer(more, true));
                remember(&mut self.items, chat, id, shown);
                self.now = Some(ChatNow::Writing);
            }
            ("item/plan/delta", None) if self.turn.is_some() => {
                self.identify_stream(params);
                let shown = chat.push(at, plan(more, false));
                remember(&mut self.items, chat, id, shown.clone());
                self.now = Some(ChatNow::Tool { item: shown });
            }
            ("item/commandExecution/outputDelta", Some(item)) => {
                chat.write_tool(item, ToolKind::Command, more)
            }
            _ => {}
        }
    }

    fn summary_delta(&mut self, chat: &mut Chat, params: &Value, at: u64) {
        let id = text(params, "itemId");
        let more = text(params, "delta");
        if id.is_empty() || id.len() > MOST_TARGET || more.is_empty() {
            return;
        }
        let index = params
            .get("summaryIndex")
            .and_then(Value::as_u64)
            .unwrap_or_default();
        if let Some(shown) = self.items.get(id) {
            if !matches!(
                chat.body(shown),
                Some(ChatBody::Reasoning { live: true, .. })
            ) {
                return;
            }
            if self
                .summary_part
                .as_ref()
                .is_some_and(|(last, part)| last == id && *part != index)
            {
                chat.write(shown, "\n\n");
            }
            chat.write(shown, more);
        } else {
            self.identify_stream(params);
            let shown = chat.push(at, reasoning(more, true));
            remember(&mut self.items, chat, id, shown);
        }
        self.summary_part = Some((id.to_owned(), index));
        self.now = Some(ChatNow::Thinking);
    }

    fn summary(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        if id.is_empty() || id.len() > MOST_TARGET {
            return;
        }
        // `content` and textDelta are model-private; only the separate summary is displayable.
        let summary = joined(
            list(item, "summary").filter_map(Value::as_str),
            "\n\n",
            MOST_TEXT,
        );
        match self.items.get(id) {
            Some(shown) if !matches!(chat.body(shown), Some(ChatBody::Reasoning { .. })) => return,
            Some(shown) if done && summary.is_empty() => chat.finish_text(shown),
            Some(shown) if done => chat.put(shown, reasoning(&summary, false)),
            None if !summary.is_empty() => {
                let shown = chat.push(at, reasoning(&summary, !done));
                remember(&mut self.items, chat, id, shown);
            }
            _ => {}
        }
        if !done {
            self.summary_part = item
                .get("summary")
                .and_then(Value::as_array)
                .and_then(|parts| parts.len().checked_sub(1))
                .map(|index| (id.to_owned(), index as u64));
            self.now = Some(ChatNow::Thinking);
        } else if self.now == Some(ChatNow::Thinking) {
            self.now = None;
        }
    }

    fn child(&mut self, id: &str) -> &mut Child {
        if let Some(index) = self.children.iter().position(|(known, _)| known == id) {
            return &mut self.children[index].1;
        }
        if self.children.len() >= MOST_THREADS {
            self.children.pop_front();
        }
        &mut self
            .children
            .push_back_mut((id.to_owned(), Child::default()))
            .1
    }

    // Newer Codex sessions can report the helper lifecycle without a
    // collaboration call. Show the launch once and update its child in place.
    fn activity(&mut self, chat: &mut Chat, item: &Value, at: u64) {
        let id = text(item, "agentThreadId");
        if id.is_empty() || id.len() > MOST_TARGET {
            return;
        }
        let state = match text(item, "kind") {
            "started" => ToolState::Running,
            "completed" => ToolState::Done,
            "interrupted" => ToolState::Stopped,
            // "interacted" only means someone sent the agent a message.
            _ => return,
        };
        let child = self.child(id);
        let launch = state == ToolState::Running && child.state.is_none();
        if child.name.is_empty() {
            let path = text(item, "agentPath");
            let name = path.strip_prefix("/root/").unwrap_or(path);
            start_of(name, MOST_TARGET).clone_into(&mut child.name);
        }
        if let Some(model) = words(item, "model") {
            child.model = model;
        }
        // Preserve a specific error or interruption on generic completion.
        if state.is_open() || child.state.is_none_or(ToolState::is_open) {
            child.update(state);
        }
        let Some(shown) = child.shown(id) else {
            return;
        };
        if launch {
            let tool = ChatTool {
                name: "subAgentActivity".to_owned(),
                kind: ToolKind::Agent,
                state: ToolState::Done,
                target: shown.name.clone(),
                detail: Some(delegation(String::new(), vec![shown])),
                pictures: Vec::new(),
            };
            let row = chat.push(
                at,
                ChatBody::Tool {
                    tool: Box::new(tool),
                },
            );
            remember(&mut self.items, chat, text(item, "id"), row);
        } else {
            refresh_children(chat, &[shown]);
        }
    }

    // Older calls may arrive after live activity, or vice versa. Keep one
    // bounded set of agents and update existing cards without adding steps.
    fn restore_children(&mut self, chat: &mut Chat, prior: VecDeque<(String, Child)>) {
        if self.children.is_empty() {
            self.children = prior;
            return;
        }
        let mut latest = Vec::new();
        for (id, older) in prior.into_iter().rev() {
            if let Some((_, current)) = self.children.iter_mut().find(|(known, _)| known == &id) {
                if current.name.is_empty() {
                    current.name = older.name;
                }
                if current.model.is_empty() {
                    current.model = older.model;
                }
                if current.state.is_none() {
                    current.state = older.state;
                }
                if current.state == older.state && current.text.is_empty() {
                    current.text = older.text;
                }
                if let Some(shown) = current.shown(&id) {
                    latest.push(shown);
                }
            } else if self.children.len() < MOST_THREADS {
                self.children.push_front((id, older));
            }
        }
        refresh_children(chat, &latest);
    }

    fn collab(&mut self, chat: &mut Chat, item: &Value) -> ToolDetail {
        let states = &item["agentsStates"];
        let previous = self
            .items
            .get(text(item, "id"))
            .and_then(|id| chat.tool(id))
            .and_then(|tool| match &tool.detail {
                Some(ToolDetail::Agent { children, .. }) => Some(children.as_slice()),
                _ => None,
            })
            .unwrap_or_default();
        let mut children = Vec::new();
        let mut ids = Vec::new();
        for id in list(item, "receiverThreadIds")
            .filter_map(Value::as_str)
            .chain(
                states
                    .as_object()
                    .into_iter()
                    .flat_map(|states| states.keys().map(String::as_str)),
            )
            .chain(previous.iter().map(|child| child.id.as_str()))
        {
            if id.is_empty() || id.len() > MOST_TARGET || ids.contains(&id) {
                continue;
            }
            ids.push(id);
            let child = self.child(id);
            if text(item, "tool") == "spawnAgent"
                && child.model.is_empty()
                && let Some(model) = words(item, "model")
            {
                child.model = model;
            }
            let reported = &states[id];
            match text(reported, "status") {
                "pendingInit" => child.update(ToolState::Preparing),
                "running" => child.update(ToolState::Running),
                "completed" => child.update(ToolState::Done),
                "errored" | "notFound" => child.update(ToolState::Failed),
                "interrupted" | "shutdown" => child.update(ToolState::Stopped),
                _ => {}
            }
            if let Some(message) = reported
                .get("message")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                start_of(message, MOST_TARGET * 2).clone_into(&mut child.text);
            }
            if let Some(shown) = child.shown(id) {
                children.push(shown);
            }
            if ids.len() == MOST_CHILDREN {
                break;
            }
        }
        refresh_children(chat, &children);
        delegation(words(item, "tool").unwrap_or_default(), children)
    }

    fn item(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        if id.is_empty() || id.len() > MOST_TARGET {
            return;
        }
        let kind = text(item, "type");
        if kind == "agentMessage" {
            self.message(chat, item, at, done);
            return;
        }
        if kind == "reasoning" {
            self.summary(chat, item, at, done);
            return;
        }
        if kind == "subAgentActivity" {
            if done && !self.items.contains_key(id) {
                self.activity(chat, item, at);
            }
            return;
        }
        let detail = match kind {
            DELEGATION => Some(self.collab(chat, item)),
            "mcpToolCall" => Some(mcp_call(item)),
            _ => None,
        };
        let known = self.items.get(id).cloned();
        if done
            && let Some(shown) = &known
            && matches!(&self.now, Some(ChatNow::Tool { item }) if item == shown)
        {
            self.now = None;
        }
        let places = &Places::of(chat);
        let shown = match (kind, known) {
            ("userMessage", None) => self.said_by_person(chat, item, at),
            ("contextCompaction", _) => {
                self.compaction(chat, at, done);
                None
            }
            ("plan", None) => Some(chat.push(at, plan(text(item, "text"), done))),
            ("plan", Some(shown)) if done => {
                chat.put(&shown, plan(text(item, "text"), true));
                None
            }
            ("commandExecution" | "fileChange", known) if done || known.is_none() => {
                let previous = known.as_deref().and_then(|id| chat.tool(id));
                // Keep streamed command output. A completed edit can replace the proposal.
                let mut tool = if kind == "fileChange" {
                    let Some(file) = change(item, places).or_else(|| previous.cloned()) else {
                        return;
                    };
                    file
                } else {
                    previous.cloned().unwrap_or_else(|| command(item, places))
                };
                end(&mut tool, item, done);
                if previous.is_some_and(|old| old.state == ToolState::Stopped) {
                    tool.state = ToolState::Stopped;
                }
                let body = ChatBody::Tool {
                    tool: Box::new(tool),
                };
                if let Some(shown) = known {
                    chat.put(&shown, body);
                    None
                } else {
                    Some(chat.push(at, body))
                }
            }
            (kind, None) => other(kind, item, places, done).map(|mut tool| {
                let (looked_at, for_person) = pictures_of(kind, item);
                tool.pictures = looked_at;
                tool.detail = detail;
                let shown = chat.push(
                    at,
                    ChatBody::Tool {
                        tool: Box::new(tool),
                    },
                );
                if done {
                    show(chat, at, for_person, item);
                }
                shown
            }),
            (kind, Some(shown)) if done => {
                let state = state_of(item, done);
                let (looked_at, for_person) = pictures_of(kind, item);
                chat.change_tool(&shown, |tool| {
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
            remember(&mut self.items, chat, id, shown);
        }
        if done && text(item, "type") == "plan" {
            self.plan = self.items.get(id).cloned();
        }
        if done
            && kind == "webSearch"
            && let Some(shown) = self.items.get(id)
        {
            chat.set_sources(shown, at, sources(list(item, "results")));
        }
    }

    fn compact(
        &mut self,
        thread: &str,
        queued: Option<String>,
        text: String,
        by: Option<ChatPerson>,
    ) -> Value {
        self.handed.push_back(Handed {
            n: self.sent,
            queued,
            text,
            by,
            steering: None,
        });
        json!({
            "do": "call",
            "tag": format!("compact:{}", self.sent),
            "m": "thread/compact/start",
            "p": {"threadId": thread},
        })
    }

    fn compaction(&mut self, chat: &mut Chat, at: u64, done: bool) {
        self.now = (!done).then_some(ChatNow::Compacting);
        if done {
            chat.push(
                at,
                ChatBody::Note {
                    note: ChatNote::Compacted,
                },
            );
        }
    }

    fn offer_plan(&mut self, chat: &mut Chat, turn: &Value) {
        let Some(item) = self.plan.take() else {
            return;
        };
        if text(turn, "status") != "completed"
            || chat.facts().mode != Some(ChatMode::Plan)
            || chat.queued().iter().any(|queued| !queued.terminal)
            || self.said.is_some()
        {
            return;
        }
        let Some(ToolDetail::Plan { text }) = chat.tool(&item).and_then(|tool| tool.detail.clone())
        else {
            return;
        };
        let ask = format!("plan:{item}");
        if !chat.can_ask(&ask) {
            return;
        }
        chat.change_tool(&item, |tool| tool.state = ToolState::Asking);
        chat.ask(ChatAsk {
            id: ask.clone(),
            item: Some(item.clone()),
            body: AskBody::Plan {
                text,
                choices: vec![PlanChoice::Go],
            },
        });
        self.asked.insert(
            ask,
            Asked {
                kind: AskKind::Plan,
                item,
                offer: None,
                questions: Vec::new(),
            },
        );
    }

    fn close_plan(&mut self, chat: &mut Chat) -> Vec<String> {
        let planned = self
            .asked
            .iter()
            .filter(|(_, asked)| asked.kind == AskKind::Plan)
            .map(|(ask, asked)| (ask.clone(), asked.item.clone()))
            .collect::<Vec<_>>();
        for (ask, item) in &planned {
            self.asked.remove(ask);
            chat.change_tool(item, |tool| tool.state = ToolState::Done);
        }
        chat.close_asks(|open| planned.iter().any(|(ask, _)| *ask == open.id))
    }

    fn said_by_person(&mut self, chat: &mut Chat, item: &Value, at: u64) -> Option<String> {
        let said = list(item, "content")
            .filter(|part| text(part, "type") == "text")
            .map(|part| text(part, "text"))
            .collect::<Vec<_>>()
            .join("\n");
        let pictures = list(item, "content")
            .filter_map(|part| match text(part, "type") {
                "localImage" => Some(
                    pictures::of(part)
                        .filter(|kept| !kept.name.is_empty())
                        .unwrap_or_else(|| pictures::named(text(part, "path"))),
                ),
                "image" => Some(pictures::of(part).unwrap_or_default()),
                _ => None,
            })
            .collect::<Vec<_>>();
        if said.is_empty() && pictures.is_empty() {
            return None;
        }
        let (queued, by) = match self.handed.front() {
            Some(handed) if handed.text == said => {
                let handed = self.handed.pop_front()?;
                (handed.queued, handed.by)
            }
            _ => {
                self.held = false;
                (None, self.reverted_by.remove(text(item, "id")))
            }
        };
        let mut body = pictured(&said, by, pictures);
        // Keep the original for echo matching and attachment parsing. Text
        // inside an answer is never a Kodosi handoff or file instruction.
        if let ChatBody::Person { text: display, .. } = &mut body
            && let Some(answer) = question_reply(&said)
            && list(item, "content")
                .filter(|part| !matches!(text(part, "type"), "skill" | "mention"))
                .count()
                == 1
        {
            *display = answer;
        }
        Some(match queued {
            Some(id) => {
                chat.read_queued(id.clone(), at, body);
                id
            }
            None => chat.push(at, body),
        })
    }

    // Codex's terminal is another client of the same server. For requests
    // it alone can present, expose only the route there, never the fields.
    fn terminal_question(&mut self, chat: &mut Chat, id: String) {
        self.asked.remove(&id);
        chat.ask(ChatAsk {
            id,
            item: None,
            body: AskBody::Terminal,
        });
    }

    fn request(&mut self, chat: &mut Chat, event: &Value) {
        let Some(ask) = event
            .get("id")
            .and_then(ask_name)
            .filter(|id| chat.can_ask(id))
        else {
            return;
        };
        let params = event.get("p").unwrap_or(&Value::Null);
        if !self.is_ours(params) {
            return;
        }
        let kind = match text(event, "m") {
            "item/commandExecution/requestApproval" => AskKind::Command,
            "item/fileChange/requestApproval" => AskKind::Change,
            "item/tool/requestUserInput" => return self.question(chat, ask, event, params),
            "item/permissions/requestApproval" | "mcpServer/elicitation/request" => {
                return self.terminal_question(chat, ask);
            }
            _ => return,
        };
        let Some(item) = self.items.get(text(params, "itemId")).cloned() else {
            return self.terminal_question(chat, ask);
        };
        let offered = params["availableDecisions"].as_array().map(Vec::as_slice);
        if kind == AskKind::Command
            && (!params["additionalPermissions"].is_null()
                || !params["networkApprovalContext"].is_null()
                || text(params, "command").len() > MOST_OUTPUT
                || offered.is_some_and(|options| {
                    !options.iter().any(|value| value == "accept")
                        || !options.iter().any(|value| value == "cancel")
                }))
        {
            return self.terminal_question(chat, ask);
        }
        chat.change_tool(&item, |tool| tool.state = ToolState::Asking);
        let Some(mut tool) = chat.tool(&item).cloned() else {
            return self.terminal_question(chat, ask);
        };
        if kind == AskKind::Command && !text(params, "command").is_empty() {
            let command = text(params, "command");
            tool.target = start_of(command, MOST_TARGET).to_owned();
            tool.detail = Some(ToolDetail::Command {
                command: start_of(command, MOST_OUTPUT).to_owned(),
                output: String::new(),
                background: false,
            });
        }
        let (always, offer) = match kind {
            AskKind::Command => command_offer(offered.unwrap_or_default(), &tool.target),
            AskKind::Change => {
                let target = params["grantRoot"].as_str().unwrap_or(&tool.target);
                AskAlways::rule(target.to_owned(), true)
                    .map(|rule| (rule, json!("acceptForSession")))
            }
            AskKind::Question | AskKind::Plan => None,
        }
        .unzip();
        chat.ask(ChatAsk {
            id: ask.clone(),
            item: Some(item.clone()),
            body: AskBody::Permission {
                tool: Box::new(tool),
                always,
                helper: String::new(),
            },
        });
        self.asked.insert(
            ask,
            Asked {
                kind,
                item,
                offer,
                questions: Vec::new(),
            },
        );
    }

    fn question(&mut self, chat: &mut Chat, ask: String, event: &Value, params: &Value) {
        let given = list(params, "questions")
            .take(MOST_QUESTIONS + 1)
            .collect::<Vec<_>>();
        if given.is_empty()
            || given.len() > MOST_QUESTIONS
            || given
                .iter()
                .any(|question| question.get("isSecret").and_then(Value::as_bool) == Some(true))
        {
            return self.terminal_question(chat, ask);
        }
        let questions = given
            .iter()
            .map(|each| question(each, false))
            .collect::<Vec<_>>();
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        let item = chat.push(
            at,
            ChatBody::Tool {
                tool: Box::new(ChatTool {
                    name: "request_user_input".to_owned(),
                    kind: ToolKind::Question,
                    state: ToolState::Asking,
                    target: questions[0].question.clone(),
                    detail: Some(ToolDetail::Question {
                        questions: questions.clone(),
                        answers: Vec::new(),
                    }),
                    pictures: Vec::new(),
                }),
            },
        );
        chat.ask(ChatAsk {
            id: ask.clone(),
            item: Some(item.clone()),
            body: AskBody::Question { questions },
        });
        self.asked.insert(
            ask,
            Asked {
                kind: AskKind::Question,
                item,
                offer: None,
                questions: given
                    .iter()
                    .map(|question| text(question, "id").to_owned())
                    .collect(),
            },
        );
    }

    fn end_turn(&mut self, chat: &mut Chat, turn: &Value, at: u64) -> Vec<String> {
        let stopped = self.turn.take().is_some_and(|turn| turn.stopped);
        self.now = None;
        let end = match text(turn, "status") {
            "interrupted" => TurnEnd::Stopped,
            "failed" => TurnEnd::Failed,
            _ => TurnEnd::Done,
        };
        let cancelling = stopped && end == TurnEnd::Stopped;
        let mut cancelled = Vec::new();
        chat.finish_open(!stopped && end == TurnEnd::Stopped, |id, tool| {
            if tool.in_background() {
                return false;
            }
            if cancelling && matches!(tool.detail, Some(ToolDetail::Command { .. })) {
                cancelled.push(id.to_owned());
            }
            true
        });
        if cancelling {
            self.stopped = self
                .items
                .iter()
                .filter(|(_, shown)| cancelled.contains(shown))
                .map(|(item, _)| item.clone())
                .collect();
            if let (false, Some(thread)) = (self.stopped.is_empty(), self.thread.clone()) {
                self.call(
                    &format!("background:{thread}"),
                    "thread/backgroundTerminals/list",
                    &json!({"threadId": thread}),
                );
            }
        }
        if end == TurnEnd::Failed {
            let error = turn.pointer("/error/message").and_then(Value::as_str);
            chat.push(
                at,
                ChatBody::Note {
                    note: ChatNote::Failed {
                        error: String::new(),
                        text: start_of(error.unwrap_or_default(), MOST_TARGET).to_owned(),
                    },
                },
            );
        }
        chat.push(
            at,
            ChatBody::Turn {
                end,
                ms: turn
                    .get("durationMs")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
            },
        );
        self.asked.clear();
        chat.close_asks(|_| true)
    }

    fn request_history(&mut self, chat: &Chat, thread: &str) {
        // A delayed page from before a revert still has the same thread ID.
        self.call(
            &format!("history:{}", chat.destination()),
            "thread/turns/list",
            &json!({
                "threadId": thread,
                "limit": HISTORY,
                "itemsView": "full",
                "sortDirection": "desc",
            }),
        );
    }

    fn history(
        &mut self,
        chat: &mut Chat,
        result: &Value,
        reverted_by: HashMap<String, ChatPerson>,
    ) {
        // A prompt and a later command can both arrive before the reply
        // between them. Use known rows as anchors without replaying them.
        let mut prior = Self {
            reverted_by,
            ..Self::default()
        };
        let mut current = false;
        let mut finished = Vec::new();
        chat.restore_history(|history| {
            let mut turns = list(result, "data").take(HISTORY).collect::<Vec<_>>();
            while let Some(turn) = turns.pop() {
                let active = text(turn, "status") == "inProgress";
                let id = text(turn, "id");
                prior.plan = None;
                current = active && !id.is_empty() && self.accepts_turn(id);
                if current {
                    self.turn.get_or_insert_default().identify(turn);
                }
                let at = turn["startedAt"]
                    .as_u64()
                    .unwrap_or_default()
                    .saturating_mul(1000);
                let mut overlap = false;
                let mut items = list(turn, "items").peekable();
                while let Some(item) = items.next() {
                    if let Some(shown) = self.items.get(text(item, "id")) {
                        if let Some(body) = history.after(shown) {
                            overlap = true;
                            // A delta may arrive before the history page. Only a confirmed
                            // completion can replace that draft without guessing at offsets.
                            if matches!(body, ChatBody::Text { live: true, .. })
                                && text(item, "type") == "agentMessage"
                                && (!active || item["completedAtMs"].is_u64())
                            {
                                finished.push((item, at));
                            }
                        }
                        continue;
                    }
                    let at = item["startedAtMs"].as_u64().unwrap_or(at);
                    // Text items have no status. A partial reply at the end
                    // of an active page must still accept deltas and the final text.
                    let streaming = current
                        && items.peek().is_none()
                        && item["completedAtMs"].is_null()
                        && matches!(text(item, "type"), "agentMessage" | "reasoning");
                    let done = !streaming && (!active || text(item, "status") != "inProgress");
                    prior.item(&mut history.chat, item, at, done);
                }
                if active
                    || self
                        .turn
                        .as_ref()
                        .is_some_and(|turn| turn.id.as_deref() == Some(id))
                {
                    return;
                }
                // History records the worker as interrupted even after a successful review.
                // Keep its prompt and let the following review supply the single turn end.
                if text(turn, "status") == "interrupted"
                    && let Some(next) = turns.last()
                    && text(turn, "rootTurnId") == text(next, "id")
                    && !text(next, "id").is_empty()
                    && list(next, "items").any(|item| text(item, "type") == "enteredReviewMode")
                {
                    continue;
                }
                if overlap || self.last_ended.as_deref() == Some(id) {
                    // The live end belongs to this turn. A later turn on the same
                    // page may still have replies that arrived before we joined.
                    history.after_turn();
                    continue;
                }
                let ended = turn["completedAt"]
                    .as_u64()
                    .map_or(at, |seconds| seconds.saturating_mul(1000));
                stop_open(&mut history.chat);
                prior.end_turn(&mut history.chat, turn, ended);
                prior.last_ended = words(turn, "id");
            }
        });
        for (item, at) in finished {
            self.message(chat, item, at, true);
        }
        // A completed plan item can already be in the active turn when
        // we join. Its live completion may contain no items at all.
        if current && self.plan.is_none() {
            self.plan = prior.plan.take();
        }
        self.adopt_history(chat, prior);
    }

    fn adopt_history(&mut self, chat: &mut Chat, prior: Self) {
        self.restore_children(chat, prior.children);
        for (id, shown) in prior.items {
            remember(&mut self.items, chat, &id, shown);
        }
        if self.last_ended.is_none() {
            self.last_ended = prior.last_ended;
        }
    }
}

impl Agent for Codex {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn runs<'a>(&'a self, facts: &'a ChatFacts) -> Option<(&'a str, Option<&'a str>)> {
        facts.model.as_deref().map(|model| (model, None))
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) -> Vec<String> {
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        let closed = match text(event, "k") {
            "hello" => self.hello(chat),
            "note" => self.note(chat, event, at),
            "request" => {
                self.request(chat, event);
                Vec::new()
            }
            "reply" => {
                self.reply(chat, event);
                Vec::new()
            }
            "end" => return self.lost(chat),
            _ => Vec::new(),
        };
        self.show(chat);
        closed
    }

    fn lost(&mut self, chat: &mut Chat) -> Vec<String> {
        self.linked = false;
        self.turn = None;
        self.now = None;
        self.said = None;
        self.implement = false;
        self.plan = None;
        self.handed.clear();
        chat.take_back_all();
        self.calls.clear();
        self.reverted_by.clear();
        self.stopped.clear();
        self.children.clear();
        // Old cards can outlive the bounded thread metadata cache.
        chat.change_children(|child| {
            child.state.is_open().then(|| ChatChild {
                state: ToolState::Stopped,
                ..child.clone()
            })
        });
        stop_open(chat);
        self.asked.clear();
        let closed = chat.close_asks(|_| true);
        self.show(chat);
        closed
    }

    fn back(&mut self, _: &mut Chat) {}

    fn is_linked(&self) -> bool {
        self.linked
    }

    fn conversation(&self) -> Option<&str> {
        self.thread.as_deref()
    }

    fn retry(&mut self) {
        self.held = false;
    }

    fn takes(&self, text: &str) -> bool {
        command_of(text).is_none_or(|name| matches!(name, "compact" | "plan"))
    }

    fn has(&self, queued: &str) -> bool {
        self.handed
            .iter()
            .any(|handed| handed.queued.as_deref() == Some(queued))
    }

    fn decision(
        &mut self,
        _chat: &mut Chat,
        ask: &str,
        answer: &ChatAnswer,
        by: Option<&ChatPerson>,
    ) -> Option<Value> {
        let asked = self.asked.get(ask)?;
        match (asked.kind, answer) {
            (AskKind::Question, answer) => return answers_for(&asked.questions, answer),
            (
                AskKind::Plan,
                ChatAnswer::Plan {
                    choice: PlanChoice::Go,
                },
            ) => {
                self.said = Some((IMPLEMENT.to_owned(), by.cloned()));
                self.implement = true;
                return Some(json!({"implement": true}));
            }
            (AskKind::Plan, ChatAnswer::Deny { text }) => {
                self.said = text
                    .as_deref()
                    .map(str::trim)
                    .filter(|words| !words.is_empty())
                    .map(|words| (words.to_owned(), by.cloned()));
                return Some(json!({"implement": false}));
            }
            (AskKind::Plan, _) => return None,
            _ => {}
        }
        let decision = match (asked.kind, answer) {
            (_, ChatAnswer::Allow) => json!("accept"),
            (AskKind::Command | AskKind::Change, ChatAnswer::Always) => asked.offer.clone()?,
            (_, ChatAnswer::Deny { text }) => {
                self.said = text
                    .as_deref()
                    .map(str::trim)
                    .filter(|words| !words.is_empty())
                    .map(|words| (words.to_owned(), by.cloned()));
                json!("cancel")
            }
            _ => return None,
        };
        Some(json!({"decision": decision}))
    }

    fn answered(&mut self, chat: &mut Chat, ask: &str, decision: &Value) -> bool {
        let Some(asked) = self.asked.remove(ask) else {
            return true;
        };
        chat.close_asks(|open| open.id == ask);
        if asked.kind == AskKind::Plan {
            chat.change_tool(&asked.item, |tool| tool.state = ToolState::Done);
            self.show(chat);
            return false;
        }
        if asked.kind == AskKind::Question {
            let given = asked
                .questions
                .iter()
                .map(|id| {
                    list(&decision["answers"][id], "answers")
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .collect::<Vec<_>>();
            chat.change_tool(&asked.item, |tool| {
                tool.state = ToolState::Done;
                if let Some(ToolDetail::Question { answers, .. }) = &mut tool.detail {
                    *answers = given;
                }
            });
            self.show(chat);
            return true;
        }
        let refused = text(decision, "decision") == "cancel";
        chat.change_tool(&asked.item, |tool| {
            if tool.state == ToolState::Asking {
                tool.state = if refused {
                    ToolState::Denied
                } else {
                    ToolState::Running
                };
            }
        });
        self.show(chat);
        true
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        let mut commands = self.calls.drain(..).collect::<Vec<_>>();
        let free = self.linked && !self.held && self.handed.is_empty() && chat.asks().is_empty();
        if free && let Some(steer) = self.steer(chat) {
            commands.push(steer);
            return commands;
        }
        let ready = free && self.turn.is_none();
        let (true, Some(thread)) = (ready, self.thread.clone()) else {
            return commands;
        };
        let implement = std::mem::take(&mut self.implement) && self.said.is_some();
        let next = self
            .said
            .take()
            .map(|(said, by)| (None, said, by, Vec::new(), false))
            .or_else(|| {
                let queued = chat.queued().iter().find(|queued| !queued.terminal)?;
                Some((
                    Some(queued.id.clone()),
                    queued.said.clone(),
                    queued.by.clone(),
                    queued.pictured.clone(),
                    queued.literal,
                ))
            });
        if let Some((queued, text, by, pictures, literal)) = next {
            self.sent += 1;
            if !literal && command_of(&text) == Some("compact") {
                if let Some(id) = &queued {
                    chat.give(id, ChatGiven::Turn);
                }
                commands.push(self.compact(&thread, queued, text, by));
                return commands;
            }
            let plan = if literal {
                None
            } else {
                plan_command(&text).map(str::to_owned)
            };
            let text = plan.clone().unwrap_or(text);
            let plan_mode = plan.as_ref().and_then(|_| self.plan_settings(chat));
            if plan.as_deref() == Some("") {
                if let Some(mode) = plan_mode {
                    commands.push(json!({
                        "do": "call",
                        "tag": format!("plan:{}", self.sent),
                        "m": "thread/settings/update",
                        "p": {"threadId": thread, "collaborationMode": mode},
                    }));
                    self.handed.push_back(Handed {
                        n: self.sent,
                        queued,
                        text,
                        by,
                        steering: None,
                    });
                }
                return commands;
            }
            let mut start = json!({
                "threadId": thread,
                "input": input(&text, &pictures),
            });
            if let Some(mode) = plan_mode {
                start["collaborationMode"] = mode;
            }
            let default_mode = self.default_mode.clone().or_else(|| {
                let facts = chat.facts();
                facts
                    .model
                    .clone()
                    .map(|model| (model, facts.effort.clone()))
            });
            if let (true, Some((model, effort))) = (implement, default_mode) {
                start["collaborationMode"] = json!({
                    "mode": "default",
                    "settings": {
                        "model": model,
                        "reasoning_effort": effort,
                        "developer_instructions": null,
                    },
                });
            }
            commands.push(json!({
                "do": "call",
                "tag": format!("prompt:{}", self.sent),
                "m": "turn/start",
                "p": start,
            }));
            if let Some(id) = &queued {
                chat.give(id, ChatGiven::Turn);
            }
            self.handed.push_back(Handed {
                n: self.sent,
                queued,
                text,
                by,
                steering: None,
            });
        }
        commands
    }

    fn stop(&mut self, chat: &mut Chat) -> Stop {
        let questions = chat.asks().iter().any(|open| {
            self.asked
                .get(&open.id)
                .is_none_or(|asked| asked.kind == AskKind::Question)
        });
        if !chat.asks().is_empty() && !questions {
            return Stop::Decisions(
                chat.asks()
                    .iter()
                    .map(|ask| (ask.id.clone(), json!({"decision": "cancel"})))
                    .collect(),
            );
        }
        let (Some(thread), Some(turn)) = (self.thread.clone(), &mut self.turn) else {
            return Stop::Nothing;
        };
        let Some(id) = turn.id.clone() else {
            return Stop::Nothing;
        };
        turn.stopped = true;
        Stop::Command(json!({
            "do": "call",
            "tag": "stop",
            "m": "turn/interrupt",
            "p": {"threadId": thread, "turnId": id},
        }))
    }
}

// Codex records answers to non-blocking questions as a structured user
// message. Only transform an entire reply. Quoted examples remain literal.
fn question_reply(said: &str) -> Option<String> {
    let mut message = said.trim();
    if message.starts_with("# Context from my IDE setup:\n") {
        message = message
            .rsplit_once("\n## My request for Codex:\n")?
            .1
            .trim();
    }
    let json = message
        .strip_prefix("<send_user_message_question_reply>")?
        .strip_suffix("</send_user_message_question_reply>")?;
    if json.len() > MOST_TEXT {
        return None;
    }
    let value: Value = serde_json::from_str(json).ok()?;
    let replies = value
        .as_array()
        .map_or(std::slice::from_ref(&value), Vec::as_slice);
    let mut display = String::new();
    for reply in replies {
        let question = reply["question"].as_str()?;
        let answer = reply["answer"].as_str()?;
        if text(reply, "questionItemId").is_empty() || question.is_empty() {
            return None;
        }
        if !display.is_empty() {
            display.push_str("\n\n");
        }
        display.push_str(question);
        display.push('\n');
        display.push_str(answer);
    }
    (!display.is_empty()).then_some(display)
}

fn input(text: &str, pictures: &[String]) -> Value {
    let words = (!text.is_empty() || pictures.is_empty())
        .then(|| json!({"type": "text", "text": text, "text_elements": []}));
    words
        .into_iter()
        .chain(
            pictures
                .iter()
                .map(|path| json!({"type": "localImage", "path": path})),
        )
        .collect()
}

fn command_of(text: &str) -> Option<&str> {
    let name = text
        .trim_start()
        .strip_prefix('/')?
        .split_whitespace()
        .next()?;
    name.bytes()
        .all(|letter| {
            letter.is_ascii_lowercase() || letter.is_ascii_digit() || matches!(letter, b'-' | b'_')
        })
        .then_some(name)
}

fn describe(chat: &mut Chat, thread: &Value) {
    chat.change_facts(|facts| {
        facts.model = words(thread, "model").or_else(|| facts.model.take());
        facts.effort = words(thread, "reasoningEffort").or_else(|| facts.effort.take());
        facts.folder = words(thread, "cwd").or_else(|| facts.folder.take());
    });
}

fn settings(chat: &mut Chat, settings: &Value) {
    let sandbox = settings
        .get("sandboxPolicy")
        .or_else(|| settings.get("sandbox"))
        .unwrap_or(&Value::Null);
    let effort = words(settings, "effort").or_else(|| words(settings, "reasoningEffort"));
    let mode = if text(&settings["collaborationMode"], "mode") == "plan" {
        Some(ChatMode::Plan)
    } else if text(settings, "approvalsReviewer") != "user"
        && !text(settings, "approvalsReviewer").is_empty()
    {
        Some(ChatMode::Auto)
    } else {
        match (text(settings, "approvalPolicy"), text(sandbox, "type")) {
            ("never", "dangerFullAccess") => Some(ChatMode::Unrestricted),
            ("never", _) => Some(ChatMode::Rules),
            (_, "readOnly") => Some(ChatMode::Ask),
            (_, "workspaceWrite") => Some(ChatMode::Edits),
            _ => None,
        }
    };
    chat.change_facts(|facts| {
        facts.model = words(settings, "model").or_else(|| facts.model.take());
        facts.effort = effort.or_else(|| facts.effort.take());
        facts.folder = words(settings, "cwd").or_else(|| facts.folder.take());
        facts.mode = mode.or(facts.mode);
    });
}

fn limits(chat: &mut Chat, result: &Value) {
    let limits = crate::agents::codex_limits(result);
    if result.get("rateLimits").is_some() || result.get("rateLimitsByLimitId").is_some() {
        chat.change_facts(|facts| facts.limits = limits);
    }
}

fn end(tool: &mut ChatTool, item: &Value, done: bool) {
    tool.state = state_of(item, done);
    if let Some(ToolDetail::Command {
        output, background, ..
    }) = &mut tool.detail
    {
        *background = false;
        if let Some(whole) = item.get("aggregatedOutput").and_then(Value::as_str) {
            *output = ends_of(whole, MOST_OUTPUT);
        }
    }
}

fn state_of(item: &Value, done: bool) -> ToolState {
    match text(item, "status") {
        "completed" => ToolState::Done,
        "failed" => ToolState::Failed,
        "declined" => ToolState::Denied,
        "interrupted" => ToolState::Stopped,
        // These two Codex items have no status field, even in history.
        "" if done && matches!(text(item, "type"), "webSearch" | "imageView") => ToolState::Done,
        _ => ToolState::Running,
    }
}

fn delegation(name: String, children: Vec<ChatChild>) -> ToolDetail {
    ToolDetail::Agent {
        name,
        steps: 0,
        doing: None,
        said: String::new(),
        children,
    }
}

fn refresh_children(chat: &mut Chat, latest: &[ChatChild]) {
    if latest.is_empty() {
        return;
    }
    chat.change_children(|child| {
        latest
            .iter()
            .find(|new| new.id == child.id && *new != child)
            .cloned()
    });
}

fn mcp_call(item: &Value) -> ToolDetail {
    let mut detail = mcp(text(item, "server"), text(item, "tool"), &item["arguments"]);
    if let ToolDetail::Mcp {
        output, error, ms, ..
    } = &mut detail
    {
        *output = joined(
            list(&item["result"], "content")
                .filter(|block| text(block, "type") == "text" && visible_content(block))
                .map(|block| mcp_text(text(block, "text"))),
            "\n",
            MOST_OUTPUT,
        );
        mcp_text(text(&item["error"], "message")).clone_into(error);
        *ms = item.get("durationMs").and_then(Value::as_u64);
    }
    detail
}

fn command(item: &Value, places: &Places) -> ChatTool {
    let actions = list(item, "commandActions").collect::<Vec<_>>();
    let asked = actions
        .iter()
        .map(|action| text(action, "command"))
        .filter(|command| !command.is_empty())
        .collect::<Vec<_>>()
        .join(" && ");
    let command = if asked.is_empty() {
        text(item, "command").to_owned()
    } else {
        asked
    };
    let all = |kinds: &[&str]| {
        !actions.is_empty()
            && actions
                .iter()
                .all(|action| kinds.contains(&text(action, "type")))
    };
    let (kind, target) = if all(&["read"]) {
        let names = actions
            .iter()
            .map(|action| match text(action, "path") {
                "" => text(action, "name").to_owned(),
                path => places.file(path),
            })
            .collect::<Vec<_>>()
            .join(", ");
        (ToolKind::Read, names)
    } else if all(&["search", "listFiles"]) {
        let subject = actions
            .iter()
            .find_map(|action| words(action, "query").or_else(|| words(action, "path")))
            .unwrap_or_default();
        (ToolKind::Search, subject)
    } else {
        (ToolKind::Command, command.clone())
    };
    ChatTool {
        name: "shell".to_owned(),
        kind,
        state: ToolState::Running,
        target: start_of(&target, MOST_TARGET).to_owned(),
        detail: Some(ToolDetail::Command {
            command: start_of(&command, MOST_OUTPUT).to_owned(),
            output: String::new(),
            background: false,
        }),
        pictures: Vec::new(),
    }
}

fn change(item: &Value, places: &Places) -> Option<ChatTool> {
    let changes = item.get("changes")?.as_array()?;
    let changes = &changes[..changes.len().min(diff::MOST_FILES)];
    let first = changes.first()?;
    let files = changes
        .iter()
        .map(|change| {
            let given = text(change, "diff");
            let diff_change = match text(&change["kind"], "type") {
                "add" => diff::written(given),
                "delete" => diff::between(given, ""),
                _ => diff::hunks(given),
            };
            diff_change.file(text(change, "path"))
        })
        .collect::<Vec<_>>();
    let detail = diff::detail_many(files)?;
    let names = changes
        .iter()
        .map(|change| places.file(text(change, "path")))
        .collect::<Vec<_>>()
        .join(", ");
    Some(ChatTool {
        name: "apply_patch".to_owned(),
        kind: if text(&first["kind"], "type") == "add" {
            ToolKind::Write
        } else {
            ToolKind::Edit
        },
        state: ToolState::Running,
        target: start_of(&names, MOST_TARGET).to_owned(),
        detail: Some(detail),
        pictures: Vec::new(),
    })
}

fn plan(words: &str, done: bool) -> ChatBody {
    ChatBody::Tool {
        tool: Box::new(ChatTool {
            name: "plan".to_owned(),
            kind: ToolKind::Plan,
            state: if done {
                ToolState::Done
            } else {
                ToolState::Running
            },
            target: String::new(),
            detail: Some(ToolDetail::Plan {
                text: start_of(words, MOST_TEXT).to_owned(),
            }),
            pictures: Vec::new(),
        }),
    }
}

fn show(chat: &mut Chat, at: u64, pictures: Vec<ChatPicture>, item: &Value) {
    if pictures.is_empty() {
        return;
    }
    chat.push(
        at,
        ChatBody::Pictures {
            pictures,
            text: start_of(text(item, "revisedPrompt"), MOST_TEXT).to_owned(),
        },
    );
}

fn other(kind: &str, item: &Value, places: &Places, done: bool) -> Option<ChatTool> {
    let (shown, subject) = match kind {
        "webSearch" => (ToolKind::Web, words(item, "query")),
        DELEGATION => (ToolKind::Agent, words(item, "prompt")),
        "mcpToolCall" | "dynamicToolCall" => (ToolKind::Other, words(item, "tool")),
        "imageView" => (
            ToolKind::Read,
            words(item, "path").map(|path| places.file(&path)),
        ),
        "imageGeneration" => (ToolKind::Other, words(item, "revisedPrompt")),
        _ => return None,
    };
    Some(ChatTool {
        name: kind.to_owned(),
        kind: shown,
        state: state_of(item, done),
        target: start_of(&subject.unwrap_or_default(), MOST_TARGET).to_owned(),
        detail: None,
        pictures: Vec::new(),
    })
}

fn pictures_of(kind: &str, item: &Value) -> (Vec<ChatPicture>, Vec<ChatPicture>) {
    match kind {
        "imageView" => (pictures::of(item).into_iter().collect(), Vec::new()),
        "imageGeneration" => (Vec::new(), pictures::of(item).into_iter().collect()),
        "mcpToolCall" => {
            let (for_person, looked_at): (Vec<_>, Vec<_>) = list(&item["result"], "content")
                .filter(|block| text(block, "type") == "image")
                .filter_map(|block| Some((for_person(block), pictures::of(block)?)))
                .partition(|(for_person, _)| *for_person);
            let pictures = |shown: Vec<(bool, ChatPicture)>| {
                shown.into_iter().map(|(_, picture)| picture).collect()
            };
            (pictures(looked_at), pictures(for_person))
        }
        _ => (Vec::new(), Vec::new()),
    }
}

fn for_person(block: &Value) -> bool {
    let audience = list(&block["annotations"], "audience")
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    audience.contains(&"user") && !audience.contains(&"assistant")
}

pub(super) fn take_pictures(event: &mut Value, folder: &Path) {
    match event {
        Value::Object(fields) => {
            let kind = fields
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if kind == "reasoning" {
                return;
            }
            if kind == "mcpToolCall" {
                if let Some(content) = fields
                    .get_mut("result")
                    .and_then(|result| result.get_mut("content"))
                    .and_then(Value::as_array_mut)
                {
                    for block in content
                        .iter_mut()
                        .filter(|block| text(block, "type") == "image")
                    {
                        take_pictures(block, folder);
                    }
                }
                return;
            }
            let file = |key: &str| fields.get(key).and_then(Value::as_str).map(Path::new);
            let kept = match kind {
                "localImage" | "imageView" => {
                    file("path").map(|path| pictures::keep_file(path, folder))
                }
                "imageGeneration" => file("savedPath")
                    .map(|path| pictures::keep_file(path, folder))
                    .filter(|kept| !kept.name.is_empty())
                    .or_else(|| {
                        let data = fields.get("result").and_then(Value::as_str)?;
                        Some(pictures::keep_bytes(data, folder))
                    }),
                "image" => fields
                    .get("data")
                    .or_else(|| {
                        fields
                            .get("url")
                            .filter(|url| url.as_str().is_some_and(|url| url.starts_with("data:")))
                    })
                    .and_then(Value::as_str)
                    .map(|data| pictures::keep_bytes(data, folder)),
                _ => {
                    for (key, inner) in fields.iter_mut() {
                        if key != pictures::KEY {
                            take_pictures(inner, folder);
                        }
                    }
                    return;
                }
            };
            if let Some(kept) = kept {
                fields.remove("result");
                fields.remove("data");
                fields.insert(pictures::KEY.to_owned(), pictures::shown(&kept));
            }
        }
        Value::Array(items) => {
            for item in items {
                take_pictures(item, folder);
            }
        }
        _ => {}
    }
}

pub(super) fn has_pictures(event: &Value) -> bool {
    match event {
        Value::Object(fields) => match text(event, "type") {
            "reasoning" => false,
            "mcpToolCall" => list(&event["result"], "content")
                .filter(|block| text(block, "type") == "image")
                .any(has_pictures),
            "localImage" | "imageView" | "imageGeneration" | "image" => {
                !fields.contains_key(pictures::KEY)
            }
            _ => fields.values().any(has_pictures),
        },
        Value::Array(items) => items.iter().any(has_pictures),
        _ => false,
    }
}

fn answers_for(questions: &[String], answer: &ChatAnswer) -> Option<Value> {
    let given = match answer {
        ChatAnswer::Answers { answers } if answers.len() == questions.len() => answers.clone(),
        ChatAnswer::Deny { text: Some(words) } if !words.trim().is_empty() => {
            let mut given = vec![Vec::new(); questions.len()];
            given[0] = vec![words.trim().to_owned()];
            given
        }
        _ => return None,
    };
    if given
        .iter()
        .take(if matches!(answer, ChatAnswer::Deny { .. }) {
            1
        } else {
            given.len()
        })
        .any(|labels| labels.iter().all(|label| label.trim().is_empty()))
    {
        return None;
    }
    let answers = questions
        .iter()
        .zip(given)
        .map(|(id, labels)| (id.clone(), json!({"answers": labels})))
        .collect::<Map<_, _>>();
    Some(json!({"answers": answers}))
}

fn command_offer(options: &[Value], command: &str) -> Option<(AskAlways, Value)> {
    // The session choice has a narrower lifetime than an exec policy change.
    if let Some(option) = options.iter().find(|value| *value == "acceptForSession") {
        return Some((AskAlways::rule(command.to_owned(), true)?, option.clone()));
    }
    options.iter().find_map(|decision| {
        let words = decision
            .pointer("/acceptWithExecpolicyAmendment/execpolicy_amendment")?
            .as_array()?;
        let words = words
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()?;
        Some((AskAlways::rule(words.join(" "), false)?, decision.clone()))
    })
}
