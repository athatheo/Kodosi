use std::collections::{HashMap, VecDeque};

use serde_json::{Map, Value, json};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatAsk, ChatBody, ChatContext, ChatCredits, ChatFacts,
    ChatGiven, ChatMode, ChatNote, ChatNow, ChatOption, ChatPerson, ChatQuestion, ChatStep,
    ChatTask, ChatTool, MOST_OUTPUT, MOST_TARGET, MOST_TEXT, PlanChoice, TaskState, ToolDetail,
    ToolKind, ToolState, TurnEnd,
    agent::{
        Agent, Places, Stop, answer, is_command, list, mcp, mcp_text, native_command, open_items,
        person, pictured, plan_command, reasoning, remember, show_state, sources, stop_open, text,
        words,
    },
    diff, pictures,
    state::{Chat, ends_of, start_of},
};

pub(crate) const EXTENSION: &str = include_str!("../../links/copilot.mjs");
const DRAWS: &str = "image_generation";
const MOST_HELPERS: usize = 256;
const MOST_SAID: usize = 400;
const MOST_FIELDS: usize = 8;
const MOST_CHOICES: usize = 16;
const MOST_CHANGES: usize = 16;

#[derive(Default)]
pub(super) struct Copilot {
    linked: bool,
    session: Option<String>,
    stopping: bool,
    turn: Option<Turn>,
    items: HashMap<String, String>,
    thoughts: HashMap<String, String>,
    helpers: HashMap<String, Helper>,
    helper_calls: HashMap<String, HelperCall>,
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
    began: u64,
    stopped: bool,
    failed: bool,
    refuses_messages: bool,
}

struct Helper {
    call: String,
    working: bool,
}

struct HelperCall {
    helper: String,
    tool: ChatTool,
}

struct Asked {
    call: String,
    item: Option<String>,
    kind: AskKind,
    request: Option<String>,
}

enum AskKind {
    Permission { commands: Vec<String> },
    Form { fields: Vec<Field> },
    Plan { actions: Vec<(PlanChoice, String)> },
}

struct Field {
    name: String,
    shape: Shape,
}

enum Shape {
    Text,
    Number { integer: bool },
    One(Vec<(String, String)>),
    Many(Vec<(String, String)>),
}

struct Handed {
    n: u64,
    queued: String,
    text: String,
    by: Option<ChatPerson>,
    into_turn: bool,
    mode_only: bool,
    uncertain: bool,
}

impl Copilot {
    pub(super) const NAME: &'static str = "copilot";

    fn show(&self, chat: &mut Chat) {
        show_state(chat, self.linked, self.turn.is_some(), self.now.clone());
    }

    fn hello(&mut self, chat: &mut Chat, event: &Value) -> Vec<String> {
        let session = words(event, "session");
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
        chat.set_commands([native_command("plan")]);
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
                self.end_turn(chat, at);
            }
            self.event(chat, earlier, at);
        }
        if event.get("more").and_then(Value::as_bool) != Some(true) {
            let at = chat.items().last().map_or(0, |item| item.at);
            self.end_turn(chat, at);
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
            _ if !helper.is_empty() => self.helper_event(chat, helper, event),
            "user.message" => {
                self.turn.get_or_insert_with(|| Turn {
                    began: at,
                    ..Turn::default()
                });
                self.said_by_person(chat, data, at);
            }
            "assistant.turn_start" => {
                self.turn.get_or_insert_with(|| Turn {
                    began: at,
                    ..Turn::default()
                });
            }
            "assistant.message_start" => {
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
                    let more = text(data, "text");
                    chat.change_tool(item, |tool| {
                        if let Some(ToolDetail::Command { output, .. }) = &mut tool.detail {
                            *output = ends_of(&format!("{output}{more}"), MOST_OUTPUT);
                        }
                    });
                }
            }
            "tool.execution_complete" => return self.complete(chat, data, at),
            "session.usage_info" => {
                if let Some(context) = context(data) {
                    chat.change_facts(|facts| facts.context = Some(context));
                }
            }
            "session.model_change" => {
                let model = words(data, "newModel");
                let same_model = model.is_none() || model == chat.facts().model;
                if data.get("contextTier").is_some() || !same_model {
                    self.tier = words(data, "contextTier");
                }
                chat.change_facts(|facts| {
                    facts.model = model.or_else(|| facts.model.take());
                    facts.effort = words(data, "reasoningEffort");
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
                if let Some(turn) = &mut self.turn {
                    turn.stopped = true;
                }
            }
            "session.error" => {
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
            "session.idle" => return self.end_turn(chat, at),
            _ => {}
        }
        Vec::new()
    }

    fn helper_event(&mut self, chat: &mut Chat, helper: &str, event: &Value) {
        let data = event.get("data").unwrap_or(&Value::Null);
        match text(event, "type") {
            "subagent.started" => {
                let call = text(data, "toolCallId");
                if call.is_empty() {
                    return;
                }
                if self.helpers.len() >= MOST_HELPERS {
                    self.helpers.retain(|_, helper| helper.working);
                }
                self.helpers.insert(
                    helper.to_owned(),
                    Helper {
                        call: call.to_owned(),
                        working: true,
                    },
                );
                let name = words(data, "agentName")
                    .or_else(|| words(data, "agentDisplayName"))
                    .unwrap_or_default();
                if let Some(item) = self.items.get(call) {
                    chat.change_tool(item, |tool| {
                        if let Some(ToolDetail::Agent { name: shown, .. }) = &mut tool.detail {
                            *shown = name;
                        }
                    });
                }
            }
            "tool.execution_start" => {
                let call = text(data, "toolCallId");
                let tool = described(data, &Places::of(chat));
                let step = ChatStep {
                    kind: tool.kind,
                    target: tool.target.clone(),
                };
                if !call.is_empty() && self.helpers.contains_key(helper) {
                    self.helper_calls.insert(
                        call.to_owned(),
                        HelperCall {
                            helper: helper.to_owned(),
                            tool,
                        },
                    );
                }
                self.change_helper(chat, helper, |steps, doing, _| {
                    *steps += 1;
                    *doing = Some(step);
                });
            }
            "assistant.message" => {
                let said = text(data, "content");
                if !said.is_empty() {
                    self.change_helper(chat, helper, |_, _, shown| {
                        start_of(said, MOST_SAID).clone_into(shown);
                    });
                }
            }
            "subagent.completed" | "subagent.failed" => {
                if let Some(ended) = self.helpers.get_mut(helper) {
                    ended.working = false;
                }
                self.helper_calls.retain(|_, call| call.helper != helper);
            }
            _ => {}
        }
    }

    fn change_helper(
        &self,
        chat: &mut Chat,
        helper: &str,
        change: impl FnOnce(&mut u32, &mut Option<ChatStep>, &mut String),
    ) {
        let Some(item) = self
            .helpers
            .get(helper)
            .and_then(|helper| self.items.get(&helper.call))
        else {
            return;
        };
        chat.change_tool(item, |tool| {
            if let Some(ToolDetail::Agent {
                steps, doing, said, ..
            }) = &mut tool.detail
            {
                change(steps, doing, said);
            }
        });
    }

    fn said_by_person(&mut self, chat: &mut Chat, data: &Value, at: u64) {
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
        let (queued, by) = match self.handed.as_ref() {
            Some(handed) if handed.text == said => self
                .handed
                .take()
                .map_or((None, None), |handed| (Some(handed.queued), handed.by)),
            _ => {
                self.held = false;
                (None, None)
            }
        };
        let body = pictured(said, by, pictures);
        match queued {
            Some(id) => chat.read_queued(id, at, body),
            None => {
                chat.push(at, body);
            }
        }
    }

    fn message(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let id = text(data, "messageId");
        let said = text(data, "content");
        match (self.items.get(id).cloned(), said.is_empty()) {
            (Some(item), true) => chat.remove(&item),
            (Some(item), false) => chat.put(&item, answer(said, false)),
            (None, false) => {
                let item = chat.push(at, answer(said, false));
                remember(&mut self.items, chat, id, item);
            }
            (None, true) => {}
        }
        if !id.is_empty()
            && let Some(item) = self.items.get(id)
        {
            chat.set_sources(item, at, sources(list(data, "sources")));
        }
        if self.now == Some(ChatNow::Writing) {
            self.now = None;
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
        let drew = chat.tool(&item).is_some_and(|tool| {
            tool.name == DRAWS && !matches!(tool.detail, Some(ToolDetail::Mcp { .. }))
        });
        let (for_person, looked_at): (Vec<_>, Vec<_>) = list(data, "pictures")
            .map(|got| {
                let picture = pictures::of(got).unwrap_or_default();
                (
                    drew || got.get("shown").and_then(Value::as_bool) == Some(true),
                    picture,
                )
            })
            .partition(|(for_person, _)| *for_person);
        let prompt = chat
            .tool(&item)
            .filter(|_| drew)
            .map_or_else(String::new, |tool| tool.target.clone());
        let elapsed = chat
            .items()
            .iter()
            .rev()
            .find(|shown| shown.id == item)
            .filter(|shown| shown.at != 0)
            .and_then(|shown| at.checked_sub(shown.at));
        chat.change_tool(&item, |tool| {
            if tool.state != ToolState::Denied {
                tool.state = if data.get("success").and_then(Value::as_bool) == Some(true) {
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
                Some(ToolDetail::Command { output, .. }) if output.is_empty() => {
                    *output = ends_of(shown, MOST_OUTPUT);
                }
                None if matches!(tool.kind, ToolKind::Edit | ToolKind::Write) => {
                    tool.detail = change(shown, "");
                }
                _ => {}
            }
            tool.pictures = looked_at.into_iter().map(|(_, picture)| picture).collect();
        });
        if !for_person.is_empty() {
            chat.push(
                at,
                ChatBody::Pictures {
                    pictures: for_person.into_iter().map(|(_, picture)| picture).collect(),
                    text: prompt,
                },
            );
        }
        let ended = self
            .asked
            .iter()
            .filter(|(_, asked)| asked.call == call)
            .map(|(ask, _)| ask.clone())
            .collect::<Vec<_>>();
        if ended.is_empty() {
            return Vec::new();
        }
        self.asked.retain(|ask, _| !ended.contains(ask));
        chat.close_asks(|open| ended.contains(&open.id))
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
        } else if let Some(of_helper) = self.helper_calls.get(call) {
            let mut tool = of_helper.tool.clone();
            tool.state = ToolState::Asking;
            if given.is_some() {
                tool.detail = given;
            }
            let task = self
                .helpers
                .get(&of_helper.helper)
                .and_then(|helper| self.items.get(&helper.call))
                .and_then(|item| chat.tool(item))
                .map_or_default(|task| task.target.clone());
            (None, tool, task)
        } else {
            return;
        };
        let mut commands = if text(request, "kind") == "shell"
            && request
                .get("canOfferSessionApproval")
                .and_then(Value::as_bool)
                != Some(false)
        {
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
        let Some((questions, fields)) = form_of(&event["form"]) else {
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
                kind: AskKind::Form { fields },
                request,
            },
        );
    }

    fn named(&mut self, call: &str, request: &str) {
        if request.is_empty() {
            return;
        }
        if let Some(asked) = self.asked.values_mut().find(|asked| {
            matches!(asked.kind, AskKind::Form { .. })
                && asked.call == call
                && asked.request.is_none()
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
                AskKind::Form { fields } if !refused => fields
                    .iter()
                    .map(|field| field.shown(&data["content"][&field.name]))
                    .collect(),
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

    fn end_turn(&mut self, chat: &mut Chat, at: u64) -> Vec<String> {
        self.now = None;
        let Some(turn) = self.turn.take() else {
            for item in open_items(chat) {
                chat.finish_text(&item);
            }
            return Vec::new();
        };
        stop_open(chat);
        // Withdrawing a queued message can itself end the turn. Wait for
        // the extension to say which messages it got back before retiring them.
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
        self.asked.clear();
        self.named.clear();
        self.helpers.retain(|_, helper| helper.working);
        chat.close_asks(|_| true)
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
                handed.uncertain = error.is_some();
            }
            if let Some(turn) = &mut self.turn {
                if error.is_some() {
                    turn.stopped = false;
                }
            } else {
                self.retire_handed(chat);
            }
        } else if let Some(at) = self.changes.iter().position(|change| Some(*change) == n) {
            self.changes.remove(at);
        } else {
            self.sent_message(chat, n, error, event["back"] == true);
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

    fn sent_message(&mut self, chat: &mut Chat, n: Option<u64>, error: Option<String>, back: bool) {
        let Some(handed) = self.handed.take_if(|handed| Some(handed.n) == n) else {
            return;
        };
        if let Some(error) = error {
            if handed.into_turn {
                if let Some(turn) = &mut self.turn {
                    turn.refuses_messages = true;
                }
            } else {
                chat.refuse(&handed.queued, Some(error));
                self.held = true;
            }
        } else if back {
            chat.take_back(&handed.queued);
        } else if handed.mode_only {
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
            "history" => {
                self.history(chat, event);
                Vec::new()
            }
            "event" => {
                let at = event.get("at").and_then(Value::as_u64).unwrap_or(at);
                self.event(chat, event, at)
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
        self.now = None;
        if let Some(handed) = self.handed.take()
            && (handed.uncertain || self.stopping)
        {
            chat.return_unconfirmed(&handed.queued);
        }
        self.stopping = false;
        chat.take_back_all();
        self.helpers.clear();
        self.helper_calls.clear();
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

    fn has(&self, queued: &str) -> bool {
        self.handed.iter().any(|handed| handed.queued == queued)
    }

    fn decision(
        &mut self,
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
            (AskKind::Form { fields }, ChatAnswer::Answers { answers })
                if answers.len() == fields.len() =>
            {
                let content = fields
                    .iter()
                    .zip(answers)
                    .map(|(field, given)| Some((field.name.clone(), field.value(given)?)))
                    .collect::<Option<Map<_, _>>>()?;
                json!({"action": "accept", "content": content})
            }
            (AskKind::Form { fields }, ChatAnswer::Deny { .. }) => refusal
                .and_then(|words| {
                    let field = fields.iter().find(|field| field.takes_words())?;
                    let value = field.value(&[words.to_owned()])?;
                    Some(json!({"action": "accept", "content": {field.name.clone(): value}}))
                })
                .unwrap_or_else(|| json!({"action": "decline"})),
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
            AskKind::Form { fields } if !refused => fields
                .iter()
                .map(|field| field.shown(&decision["content"][&field.name]))
                .collect(),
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
            || self.stopping
            || self.held
            || self.handed.is_some()
            || !chat.asks().is_empty()
        {
            return Vec::new();
        }
        let Some(queued) = chat.queued().first() else {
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
        let mode_only = text.is_empty() && queued.pictured.is_empty();
        self.handed = Some(Handed {
            n: self.sent,
            queued: queued_id.clone(),
            text: text.to_owned(),
            by: queued.by.clone(),
            into_turn,
            mode_only,
            uncertain: false,
        });
        let mut command = json!({"do": "prompt", "n": self.sent, "text": text});
        if !queued.pictured.is_empty() {
            command["pictures"] = json!(queued.pictured);
        }
        if plan.is_some() {
            command["mode"] = json!("plan");
        }
        if into_turn {
            command["steer"] = json!(true);
        } else if !mode_only {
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
                            AskKind::Form { .. } => json!({"action": "cancel"}),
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
        if !self.linked || !runs {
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
        usage.get("tokenLimit")?.as_u64()?,
    ))
}

fn described(data: &Value, places: &Places) -> ChatTool {
    let name = text(data, "toolName");
    let arguments = &data["arguments"];
    let server = words(data, "mcpServerDisplayName").or_else(|| words(data, "mcpServerName"));
    let file = || places.file(text(arguments, "path"));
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
            (kind, patched(patch, places), None)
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
            form_of(arguments).map(|(questions, _)| ToolDetail::Question {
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
    ChatTool {
        name: start_of(name, MOST_TARGET).to_owned(),
        kind,
        state: ToolState::Running,
        target: start_of(&target, MOST_TARGET).to_owned(),
        detail,
        pictures: Vec::new(),
    }
}

fn form_of(form: &Value) -> Option<(Vec<ChatQuestion>, Vec<Field>)> {
    let message = text(form, "message");
    let properties = form.pointer("/requestedSchema/properties")?.as_object()?;
    if properties.is_empty() || properties.len() > MOST_FIELDS {
        return None;
    }
    let mut questions = Vec::new();
    let mut fields = Vec::new();
    for (index, (name, schema)) in properties.iter().enumerate() {
        let shape = shape_of(schema)?;
        let title = text(schema, "title");
        let about = Some(text(schema, "description"))
            .filter(|about| !about.is_empty())
            .unwrap_or(title);
        let question = if index == 0 && !message.is_empty() {
            message
        } else if !about.is_empty() {
            about
        } else {
            name.as_str()
        };
        let options = match &shape {
            Shape::One(choices) | Shape::Many(choices) => choices
                .iter()
                .map(|(label, _)| ChatOption {
                    label: label.clone(),
                    description: String::new(),
                })
                .collect(),
            Shape::Text | Shape::Number { .. } => Vec::new(),
        };
        questions.push(ChatQuestion {
            question: start_of(question, MOST_TARGET * 2).to_owned(),
            header: start_of(if title == question { "" } else { title }, MOST_TARGET).to_owned(),
            multiple: matches!(shape, Shape::Many(_)),
            options,
        });
        fields.push(Field {
            name: name.clone(),
            shape,
        });
    }
    let words = fields
        .iter()
        .any(|field| matches!(field.shape, Shape::Text | Shape::Number { .. }));
    (!words || fields.len() == 1).then_some((questions, fields))
}

fn shape_of(schema: &Value) -> Option<Shape> {
    match text(schema, "type") {
        "string" => Some(schema.get("enum").and_then(Value::as_array).map_or_else(
            || {
                if schema.get("oneOf").is_some() {
                    Shape::One(titled(list(schema, "oneOf")))
                } else {
                    Shape::Text
                }
            },
            |values| {
                let names = schema.get("enumNames").and_then(Value::as_array);
                Shape::One(
                    values
                        .iter()
                        .enumerate()
                        .filter_map(|(index, value)| {
                            let value = value.as_str()?;
                            let label = names
                                .and_then(|names| names.get(index))
                                .and_then(Value::as_str)
                                .unwrap_or(value);
                            Some(choice(label, value))
                        })
                        .take(MOST_CHOICES)
                        .collect(),
                )
            },
        )),
        "array" => {
            let items = &schema["items"];
            let choices = items.get("enum").and_then(Value::as_array).map_or_else(
                || titled(list(items, "anyOf")),
                |values| {
                    values
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|value| choice(value, value))
                        .take(MOST_CHOICES)
                        .collect()
                },
            );
            (!choices.is_empty()).then_some(Shape::Many(choices))
        }
        "number" => Some(Shape::Number { integer: false }),
        "integer" => Some(Shape::Number { integer: true }),
        _ => None,
    }
}

fn titled<'a>(choices: impl Iterator<Item = &'a Value>) -> Vec<(String, String)> {
    choices
        .filter_map(|each| {
            let value = each.get("const")?.as_str()?;
            let label = Some(text(each, "title"))
                .filter(|title| !title.is_empty())
                .unwrap_or(value);
            Some(choice(label, value))
        })
        .take(MOST_CHOICES)
        .collect()
}

fn choice(label: &str, value: &str) -> (String, String) {
    (start_of(label, MOST_TARGET).to_owned(), value.to_owned())
}

impl Field {
    fn value(&self, given: &[String]) -> Option<Value> {
        let given = given
            .iter()
            .map(|part| part.trim())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let first = *given.first()?;
        Some(match &self.shape {
            Shape::Text => Value::String(given.join(", ")),
            Shape::Number { integer: true } => json!(first.parse::<i64>().ok()?),
            Shape::Number { integer: false } => json!(first.parse::<f64>().ok()?),
            Shape::One(choices) => Value::String(chosen(choices, first)),
            Shape::Many(choices) => given
                .iter()
                .map(|label| Value::String(chosen(choices, label)))
                .collect(),
        })
    }

    fn takes_words(&self) -> bool {
        matches!(
            self.shape,
            Shape::Text | Shape::Number { .. } | Shape::One(_)
        )
    }

    fn shown(&self, value: &Value) -> String {
        let label = |value: &str| match &self.shape {
            Shape::One(choices) | Shape::Many(choices) => choices
                .iter()
                .find(|(_, of)| of == value)
                .map_or(value, |(label, _)| label.as_str())
                .to_owned(),
            Shape::Text | Shape::Number { .. } => value.to_owned(),
        };
        match value {
            Value::String(value) => label(value),
            Value::Array(values) => values
                .iter()
                .filter_map(Value::as_str)
                .map(label)
                .collect::<Vec<_>>()
                .join(", "),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        }
    }
}

fn chosen(choices: &[(String, String)], label: &str) -> String {
    choices
        .iter()
        .find(|(shown, _)| shown == label)
        .map_or(label, |(_, value)| value.as_str())
        .to_owned()
}

fn patched(patch: &str, places: &Places) -> String {
    patch
        .lines()
        .filter_map(|line| {
            ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
                .iter()
                .find_map(|start| line.strip_prefix(start))
        })
        .map(|path| places.file(path))
        .collect::<Vec<_>>()
        .join(", ")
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
    let mut current_path: Option<String> = None;
    let mut current_hunks = String::new();
    let mut in_hunk = false;
    let flush = |files: &mut Vec<super::FileChange>,
                 named: &mut Option<String>,
                 hunks: &mut String,
                 fallback: &str| {
        if !hunks.is_empty() {
            let file_path = named
                .take()
                .filter(|p| !p.is_empty())
                .or_else(|| (!fallback.is_empty()).then(|| fallback.to_owned()))
                .unwrap_or_default();
            files.push(diff::hunks(hunks).file(file_path));
            hunks.clear();
        } else {
            named.take();
        }
    };
    for line in given.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush(&mut files, &mut current_path, &mut current_hunks, path);
            in_hunk = false;
            if let Some((_, b)) = rest.split_once(" b")
                && b.starts_with('/')
            {
                current_path = Some(b.to_owned());
            }
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk {
            current_hunks.push_str(line);
            current_hunks.push('\n');
        } else if let Some(file) = line.strip_prefix("+++ b")
            && file.starts_with('/')
        {
            current_path = Some(file.to_owned());
        } else if let Some(file) = line.strip_prefix("+++ ")
            && file != "/dev/null"
        {
            current_path = Some(file.to_owned());
        } else if let Some(file) = line.strip_prefix("--- a")
            && file.starts_with('/')
            && current_path.is_none()
        {
            current_path = Some(file.to_owned());
        }
    }
    flush(&mut files, &mut current_path, &mut current_hunks, path);
    if files.len() == 1 && !path.is_empty() {
        files[0].path = path.to_owned();
    }
    diff::detail_many(files)
}

fn change_of(old: &str, new: &str, path: &str) -> Option<ToolDetail> {
    if old.is_empty() && new.is_empty() {
        return None;
    }
    Some(diff::between(old, new).detail(path.to_owned()))
}
