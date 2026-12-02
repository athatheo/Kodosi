//! Chat adapter for Antigravity CLI over the Agent Client Protocol (ACP).
//!
//! Antigravity CLI has no extension interface for its terminal app to report through, so its chat
//! runs a conversation of its own: `kodosi acp` runs `agy acp` in the terminal and forwards raw ACP
//! messages here; this adapter drives the conversation lifecycle and translates updates and permission
//! responses. Field parsing is lenient so schema changes across agent updates degrade gracefully
//! instead of breaking chat.

use std::collections::{HashMap, HashSet, VecDeque};

use base64::Engine as _;
use serde_json::{Value, json};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatAsk, ChatBody, ChatCommand, ChatContext, ChatMode,
    ChatNote, ChatNow, ChatOption, ChatPerson, ChatPicture, ChatQuestion, ChatTask, ChatTool,
    MOST_OPTIONS, MOST_OUTPUT, MOST_QUESTIONS, MOST_TARGET, MOST_TEXT, TaskState, ToolDetail,
    ToolKind, ToolState, TurnEnd,
    agent::{
        Agent, Places, Stop, answer, list, open_items, pictured, remember, show_state, stop_open,
        text, words,
    },
    diff,
    mention::{picture, with_pictures},
    pictures,
    state::{Chat, ends_of, start_of},
};
use crate::{
    agents::UsageGroup,
    terminal::{Picture, TerminalFace},
};

/// ACP JSON-RPC error code for "Authentication required".
const SIGNED_OUT: i64 = -32000;
/// The tool whose questions the agent asks the person in a form.
const ASK_QUESTION: &str = "ask_question";
const INVOKE_SUBAGENT: &str = "invoke_subagent";
/// The free answer that a form takes beside the choices of its question `q1` is `q1_other`.
const OTHER: &str = "_other";
/// Synthetic command handled by `acp.rs` rather than forwarded to the ACP server.
pub(super) const SIGN_IN: &str = "kodosi/signIn";
/// The request of the server that asks the person questions in a form.
pub(super) const FORM: &str = "elicitation/create";
/// The pictures that the chat remembers having shown, as a tool call's updates repeat them.
const MOST_SHOWN: usize = 1024;

#[derive(Default)]
pub(super) struct Antigravity {
    linked: bool,
    offers: Offers,
    folder: String,
    start: Value,
    conversation: Option<String>,
    starting: bool,
    turn: Option<Turn>,
    items: HashMap<String, String>,
    writing: Option<String>,
    told: Option<String>,
    asked: HashMap<String, Asked>,
    calls: VecDeque<Value>,
    sent: u64,
    /// The reason that a person gave for a denial, which goes to the agent as their next words.
    said: Option<(String, Option<ChatPerson>)>,
    options: Vec<Value>,
    modes: Vec<String>,
    models: Vec<String>,
    /// The limits of the plan by the group of models that shares them.
    plan: Vec<UsageGroup>,
    now: Option<ChatNow>,
    /// The names of the pictures that the chat showed for the person.
    shown: HashSet<String>,
}

#[derive(Default, Clone, Copy)]
struct Offers {
    loads: bool,
    unrestricted: bool,
    /// The agent takes pictures in a prompt.
    pictures: bool,
}

/// A prompt sent while a turn runs steers that turn, and the server then ends the earlier prompt
/// at once, so only the reply to the latest prompt ends the turn.
struct Turn {
    at: u64,
    stopped: bool,
    prompt: u64,
    handed: Option<Handed>,
}

struct Handed {
    queued: Option<String>,
    text: String,
    by: Option<ChatPerson>,
    pictures: Vec<ChatPicture>,
}

struct Asked {
    item: String,
    asks: Asks,
}

enum Asks {
    Permission { options: Vec<Value> },
    Form { fields: Vec<Field> },
}

/// A question of a form: the key of its answer, the value of each choice by its label, and the
/// key of the free answer that it takes beside them.
struct Field {
    key: String,
    choices: Vec<(String, Value)>,
    other: Option<String>,
    multiple: bool,
}

impl Antigravity {
    pub(super) const NAME: &'static str = "antigravity";

    fn show(&self, chat: &mut Chat) {
        let background = open_items(chat)
            .iter()
            .filter(|item| {
                chat.tool(item).is_some_and(|tool| {
                    matches!(
                        tool.detail,
                        Some(ToolDetail::Command {
                            background: true,
                            ..
                        })
                    )
                })
            })
            .count();
        chat.change_facts(|facts| facts.background = u32::try_from(background).unwrap_or(u32::MAX));
        show_state(chat, self.linked, self.turn.is_some(), self.now.clone());
    }

    fn call(&mut self, tag: &str, method: &str, params: Value) {
        let mut call = json!({"tag": tag, "m": method});
        call["p"] = params;
        self.calls.push_back(call);
    }

    fn session_params(&self, mut params: Value) -> Value {
        params["cwd"] = json!(self.folder);
        params["mcpServers"] = json!([]);
        params
    }

    fn hello(&mut self, chat: &mut Chat, event: &Value) -> Vec<String> {
        let closed = chat.close_asks(|_| true);
        chat.reset();
        let started = event.get("started").unwrap_or(&Value::Null);
        let capabilities = started.get("agentCapabilities").unwrap_or(&Value::Null);
        *self = Self {
            linked: true,
            offers: Offers {
                loads: capabilities.get("loadSession").and_then(Value::as_bool) == Some(true),
                unrestricted: list(event, "arguments")
                    .any(|argument| argument == "--dangerously-skip-permissions"),
                pictures: capabilities
                    .pointer("/promptCapabilities/image")
                    .and_then(Value::as_bool)
                    == Some(true),
            },
            folder: text(event, "folder").to_owned(),
            start: event.get("start").cloned().unwrap_or(Value::Null),
            starting: true,
            ..Self::default()
        };
        let version = started
            .pointer("/agentInfo/version")
            .and_then(Value::as_str)
            .map(|version| start_of(version, 32).to_owned());
        let folder = Some(self.folder.clone()).filter(|folder| !folder.is_empty());
        chat.change_facts(|facts| {
            *facts = super::ChatFacts {
                agent: Some(Self::NAME.to_owned()),
                version,
                folder,
                ..super::ChatFacts::default()
            };
        });
        match words(&self.start, "resume") {
            Some(conversation) if self.offers.loads => {
                let params = self.session_params(json!({"sessionId": conversation}));
                self.conversation = Some(conversation);
                self.call("session:load", "session/load", params);
            }
            _ => {
                let params = self.session_params(json!({}));
                self.call("session:new", "session/new", params);
            }
        }
        closed
    }

    fn reply(&mut self, chat: &mut Chat, event: &Value) {
        let (tag, name) = text(event, "tag")
            .split_once(':')
            .unwrap_or_else(|| (text(event, "tag"), ""));
        let result = event.get("r").filter(|result| !result.is_null());
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        match (tag, result) {
            ("session", Some(result)) => {
                if let Some(conversation) = words(result, "sessionId") {
                    self.conversation = Some(conversation);
                }
                let first = text(&self.start, "prompt").trim();
                if name == "new" && !first.is_empty() {
                    chat.queue(first.to_owned(), None, Vec::new());
                }
                self.finish_writing(chat);
                self.took(chat, result);
                // A message waits for the chosen model, whose effort follows it.
                self.starting = self.choose(result);
            }
            ("session", None) => self.not_started(chat, name, event, at),
            ("prompt", result) if self.is_latest(name) => self.end_turn(chat, result, event, at),
            ("mode" | "option", Some(result)) => {
                self.took(chat, result);
                // Available effort levels depend on the selected model, so apply effort only after
                // the model change returns updated config options.
                if name == "model" {
                    self.starting = false;
                    self.choose_effort();
                }
            }
            ("mode" | "option", None) => {
                if name == "model" {
                    self.starting = false;
                }
                failed(chat, event, at);
            }
            _ => {}
        }
    }

    fn not_started(&mut self, chat: &mut Chat, name: &str, event: &Value, at: u64) {
        self.starting = false;
        if event.pointer("/e/code").and_then(Value::as_i64) == Some(SIGNED_OUT) {
            chat.push(
                at,
                ChatBody::Note {
                    note: ChatNote::SignedOut,
                },
            );
            self.conversation = None;
            self.calls.push_back(json!({"m": SIGN_IN}));
            return;
        }
        if name == "load" {
            chat.reset();
            let params = self.session_params(json!({}));
            self.conversation = None;
            self.starting = true;
            self.call("session:new", "session/new", params);
            return;
        }
        failed(chat, event, at);
        self.conversation = None;
    }

    /// Applies CLI startup choices (`mode`, `model`, `effort`) that differ from the conversation's
    /// current values and are offered by this account. Unavailable modes (such as `auto`) are
    /// ignored rather than failing startup. Returns whether the model is still changing.
    fn choose(&mut self, result: &Value) -> bool {
        let Some(conversation) = self.conversation.clone() else {
            return false;
        };
        if let Some(mode) = self.start.get("mode").and_then(Value::as_str) {
            let mode = if mode.is_empty() { "default" } else { mode };
            if result.pointer("/modes/currentModeId") != Some(&json!(mode))
                && self.modes.iter().any(|offered| offered == mode)
            {
                self.call(
                    "mode",
                    "session/set_mode",
                    json!({"sessionId": conversation, "modeId": mode}),
                );
            }
        }
        if let (Some(model), Some(option)) = (words(&self.start, "model"), self.model_option())
            && text(&option, "currentValue") != model
            && (offers(&option, &model) || self.models.contains(&model))
        {
            self.set("option:model", &conversation, &option, &model);
            return true;
        }
        self.choose_effort();
        false
    }

    fn choose_effort(&mut self) {
        if let (Some(conversation), Some(effort), Some(option)) = (
            self.conversation.clone(),
            words(&self.start, "effort"),
            self.effort_option(),
        ) && text(&option, "currentValue") != effort
            && offers(&option, &effort)
        {
            self.set("option:effort", &conversation, &option, &effort);
        }
    }

    fn set(&mut self, tag: &str, conversation: &str, option: &Value, value: &str) {
        self.call(
            tag,
            "session/set_config_option",
            json!({"sessionId": conversation, "configId": text(option, "id"), "value": value}),
        );
    }

    fn model_option(&self) -> Option<Value> {
        self.options
            .iter()
            .find(|option| text(option, "id") == "model" || text(option, "category") == "model")
            .cloned()
    }

    fn effort_option(&self) -> Option<Value> {
        self.options
            .iter()
            .find(|option| text(option, "category") == "thought_level")
            .cloned()
    }

    fn took(&mut self, chat: &mut Chat, result: &Value) {
        if let Some(modes) = result.pointer("/modes/availableModes") {
            self.modes = list_of(modes, "id");
        }
        if let Some(models) = result.pointer("/models/availableModels") {
            self.models = list_of(models, "modelId");
        }
        if let Some(options) = result.get("configOptions").and_then(Value::as_array) {
            self.options.clone_from(options);
            self.show_options(chat);
        }
        if let Some(mode) = result
            .pointer("/modes/currentModeId")
            .and_then(Value::as_str)
        {
            self.show_mode(chat, mode);
        }
    }

    fn show_options(&self, chat: &mut Chat) {
        let model = self.model_option();
        let effort = self.effort_option();
        let limits = self.plan_limits();
        chat.change_facts(|facts| {
            facts.model = model
                .as_ref()
                .and_then(|option| words(option, "currentValue"))
                .or_else(|| facts.model.take());
            facts.effort = effort
                .as_ref()
                .and_then(|option| words(option, "currentValue"))
                .or_else(|| facts.effort.take());
            facts.limits = limits;
        });
    }

    /// The limits of the group of models that holds the current model. A group names its models
    /// as the model option names them.
    fn plan_limits(&self) -> Vec<crate::agents::UsageLimit> {
        let Some(name) = self.model_option().and_then(|option| {
            let current = text(&option, "currentValue").to_owned();
            choices(&option)
                .find(|choice| text(choice, "value") == current)
                .and_then(|choice| words(choice, "name"))
        }) else {
            return Vec::new();
        };
        self.plan
            .iter()
            .find(|group| group.models.contains(&name))
            .map_or_default(|group| group.limits.clone())
    }

    fn show_mode(&self, chat: &mut Chat, mode: &str) {
        let mode = match mode {
            _ if self.offers.unrestricted => Some(ChatMode::Unrestricted),
            "default" => Some(ChatMode::Ask),
            "accept-edits" => Some(ChatMode::Edits),
            "plan" => Some(ChatMode::Plan),
            "auto" => Some(ChatMode::Auto),
            _ => None,
        };
        chat.change_facts(|facts| facts.mode = mode.or(facts.mode));
    }

    /// Commits a prompt sent in `commands()` to the chat once the server responds.
    fn begin(&mut self, chat: &mut Chat, at: u64) {
        let Some(handed) = self.turn.as_mut().and_then(|turn| turn.handed.take()) else {
            return;
        };
        if let Some(queued) = &handed.queued {
            chat.unqueue(queued);
        }
        self.told = None;
        self.finish_writing(chat);
        chat.push(at, pictured(&handed.text, handed.by, handed.pictures));
    }

    fn cancel(&mut self) -> Option<Value> {
        let conversation = self.conversation.clone()?;
        self.turn.as_mut()?.stopped = true;
        Some(json!({
            "tag": "stop",
            "m": "session/cancel",
            "p": {"sessionId": conversation},
            "notify": true,
        }))
    }

    /// The prompt of a message, with what the chat shows of it: the words and an image of each
    /// picture at `paths` where the agent takes pictures, else the words and a line that names
    /// each of their files.
    fn prompt(&self, said: String, paths: &[String]) -> (String, Vec<Value>, Vec<ChatPicture>) {
        if !self.offers.pictures {
            let text = with_pictures(&said, paths);
            let prompt = vec![json!({"type": "text", "text": text})];
            return (text, prompt, Vec::new());
        }
        let (pictures, images): (Vec<_>, Vec<_>) = paths
            .iter()
            .filter_map(|path| Some((picture(path), image(path)?)))
            .unzip();
        let prompt = (!said.is_empty() || images.is_empty())
            .then(|| json!({"type": "text", "text": said}))
            .into_iter()
            .chain(images)
            .collect();
        (said, prompt, pictures)
    }

    fn note(&mut self, chat: &mut Chat, event: &Value, at: u64) -> Vec<String> {
        let params = event.get("p").unwrap_or(&Value::Null);
        if text(event, "m") != "session/update"
            || self
                .conversation
                .as_deref()
                .is_some_and(|conversation| text(params, "sessionId") != conversation)
        {
            return Vec::new();
        }
        let update = params.get("update").unwrap_or(&Value::Null);
        match text(update, "sessionUpdate") {
            "user_message_chunk" => self.told(chat, update, at),
            "agent_message_chunk" => self.write(chat, update, at),
            "agent_thought_chunk" => {
                if self.turn.is_some() {
                    self.now = Some(ChatNow::Thinking);
                }
            }
            "tool_call" | "tool_call_update" => {
                self.tool(chat, update, at);
            }
            "plan" => chat.set_tasks(list(update, "entries").map(|entry| ChatTask {
                text: text(entry, "content").to_owned(),
                state: match text(entry, "status") {
                    "completed" => TaskState::Done,
                    "in_progress" => TaskState::Working,
                    _ => TaskState::Pending,
                },
            })),
            "current_mode_update" => self.show_mode(chat, text(update, "currentModeId")),
            "config_option_update" => self.took(chat, update),
            "available_commands_update" => {
                chat.set_commands(list(update, "availableCommands").filter_map(|command| {
                    Some(ChatCommand {
                        name: words(command, "name")?,
                        description: start_of(text(command, "description"), MOST_TARGET).to_owned(),
                        opens: None,
                        terminal: false,
                    })
                }));
            }
            "usage_update" => {
                if let (Some(tokens), Some(window)) = (
                    update.get("used").and_then(Value::as_u64),
                    update.get("size").and_then(Value::as_u64),
                ) {
                    chat.change_facts(|facts| {
                        facts.context = Some(ChatContext::of(tokens, window));
                    });
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Appends `user_message_chunk` history while a conversation loads: the person's words, and a picture
    /// for each image. Ignored during an active turn because `begin()` already recorded the outgoing
    /// user message.
    fn told(&mut self, chat: &mut Chat, update: &Value, at: u64) {
        if self.turn.is_some() {
            return;
        }
        let content = update.get("content").unwrap_or(&Value::Null);
        let (more, image) = match text(content, "type") {
            "text" => (text(content, "text"), None),
            "image" => ("", Some(pictures::of(content).unwrap_or_default())),
            _ => return,
        };
        self.finish_writing(chat);
        if let Some(item) = self.told.clone()
            && let Some(ChatBody::Person { text, pictures, .. }) = chat.body(&item)
        {
            let words = format!("{text}{more}");
            let pictures = pictures.iter().cloned().chain(image).collect();
            chat.put(&item, pictured(&words, None, pictures));
        } else {
            self.told = Some(chat.push(at, pictured(more, None, image.into_iter().collect())));
        }
    }

    fn write(&mut self, chat: &mut Chat, update: &Value, at: u64) {
        let content = update.get("content").unwrap_or(&Value::Null);
        if text(content, "type") == "image" {
            self.told = None;
            self.finish_writing(chat);
            self.show_pictures(chat, at, vec![pictures::of(content).unwrap_or_default()]);
            return;
        }
        let Some(more) = content_text(update) else {
            return;
        };
        self.told = None;
        if self.turn.is_some() {
            self.now = Some(ChatNow::Writing);
        }
        match &self.writing {
            Some(item) => chat.write(item, more),
            None => self.writing = Some(chat.push(at, answer(more, self.turn.is_some()))),
        }
    }

    fn finish_writing(&mut self, chat: &mut Chat) {
        if let Some(item) = self.writing.take()
            && let Some(ChatBody::Text { text, .. }) = chat.body(&item).cloned()
        {
            chat.put(&item, answer(&text, false));
        }
    }

    /// Shows the pictures that the agent made or addresses to the person, each once.
    fn show_pictures(&mut self, chat: &mut Chat, at: u64, pictures: Vec<ChatPicture>) {
        if self.shown.len() >= MOST_SHOWN {
            self.shown.clear();
        }
        let pictures = pictures
            .into_iter()
            .filter(|picture| picture.name.is_empty() || self.shown.insert(picture.name.clone()))
            .collect::<Vec<_>>();
        if !pictures.is_empty() {
            chat.push(
                at,
                ChatBody::Pictures {
                    pictures,
                    text: String::new(),
                },
            );
        }
    }

    fn tool(&mut self, chat: &mut Chat, update: &Value, at: u64) -> Option<()> {
        let id = words(update, "toolCallId")?;
        self.told = None;
        self.finish_writing(chat);
        let item = self.item_of(chat, &id, update, at);
        let (looked_at, for_person) = pictures_of(update);
        self.show_pictures(chat, at, for_person);
        let stopped = self.turn.as_ref().is_some_and(|turn| turn.stopped);
        let asking = self.asked.values().any(|asked| asked.item == item);
        let places = Places::of(chat);
        chat.change_tool(&item, |tool| {
            news(tool, update, &places);
            if let Some(looked_at) = looked_at {
                tool.pictures = looked_at;
            }
            if stopped && tool.state == ToolState::Failed {
                tool.state = ToolState::Stopped;
            } else if asking && tool.state.is_open() {
                tool.state = ToolState::Asking;
            }
        });
        if self.turn.is_some() && chat.tool(&item).is_some_and(|tool| tool.state.is_open()) {
            self.now = Some(ChatNow::Tool { item });
        }
        Some(())
    }

    fn item_of(&mut self, chat: &mut Chat, id: &str, update: &Value, at: u64) -> String {
        if let Some(item) = self.items.get(id) {
            return item.clone();
        }
        let item = chat.push(
            at,
            ChatBody::Tool {
                tool: Box::new(described(update)),
            },
        );
        remember(&mut self.items, chat, id, item.clone());
        item
    }

    fn request(&mut self, chat: &mut Chat, event: &Value) {
        let Some(ask) = event.get("id").and_then(ask_name) else {
            return;
        };
        let params = event.get("p").unwrap_or(&Value::Null);
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        self.finish_writing(chat);
        if text(event, "m") == FORM {
            self.form(chat, ask, params, at);
        } else {
            self.permission(chat, ask, params, at);
        }
    }

    fn permission(&mut self, chat: &mut Chat, ask: String, params: &Value, at: u64) {
        let call = params.get("toolCall").unwrap_or(&Value::Null);
        let options = list(params, "options")
            .take(MOST_OPTIONS)
            .cloned()
            .collect::<Vec<_>>();
        let item = self.item_of(chat, text(call, "toolCallId"), call, at);
        let places = Places::of(chat);
        chat.change_tool(&item, |tool| {
            news(tool, call, &places);
            tool.state = ToolState::Asking;
        });
        let Some(tool) = chat.tool(&item).cloned() else {
            return;
        };
        let always = options
            .iter()
            .any(|option| text(option, "kind") == "allow_always")
            .then(|| AskAlways::Rule {
                tool: tool.name.clone(),
                text: if tool.target.is_empty() {
                    tool.name.clone()
                } else {
                    tool.target.clone()
                },
            });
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
                item,
                asks: Asks::Permission { options },
            },
        );
    }

    /// Opens the questions that the agent asks in a form, on the item of the tool that asks them.
    fn form(&mut self, chat: &mut Chat, ask: String, params: &Value, at: u64) {
        let (questions, fields): (Vec<_>, Vec<_>) =
            form_questions(params.get("requestedSchema").unwrap_or(&Value::Null)).unzip();
        let first = questions
            .first()
            .map(|question| question.question.clone())
            .or_else(|| words(params, "message"))
            .unwrap_or_default();
        let item = self
            .items
            .get(text(params, "toolCallId"))
            .cloned()
            .unwrap_or_else(|| {
                chat.push(
                    at,
                    ChatBody::Tool {
                        tool: Box::new(ChatTool {
                            name: ASK_QUESTION.to_owned(),
                            kind: ToolKind::Question,
                            state: ToolState::Asking,
                            target: String::new(),
                            detail: None,
                            ms: None,
                            pictures: Vec::new(),
                        }),
                    },
                )
            });
        chat.change_tool(&item, |tool| {
            tool.kind = ToolKind::Question;
            tool.state = ToolState::Asking;
            tool.target.clone_from(&first);
            tool.detail = Some(ToolDetail::Question {
                questions: questions.clone(),
                answers: Vec::new(),
            });
        });
        chat.ask(ChatAsk {
            id: ask.clone(),
            item: Some(item.clone()),
            body: AskBody::Question { questions },
        });
        self.asked.insert(
            ask,
            Asked {
                item,
                asks: Asks::Form { fields },
            },
        );
    }

    fn end_turn(&mut self, chat: &mut Chat, result: Option<&Value>, event: &Value, at: u64) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        self.now = None;
        self.finish_writing(chat);
        let end = match result.map(|result| text(result, "stopReason")) {
            Some("end_turn") => TurnEnd::Done,
            Some("cancelled") => TurnEnd::Stopped,
            Some("refusal") => TurnEnd::Refused,
            Some(_) => TurnEnd::Failed,
            None if turn.stopped => TurnEnd::Stopped,
            None => {
                failed(chat, event, at);
                TurnEnd::Failed
            }
        };
        for item in open_items(chat) {
            chat.change_tool(&item, |tool| {
                // Commands still running when a turn finishes normally continue in the background.
                if let (ToolState::Running, Some(ToolDetail::Command { background, .. })) =
                    (tool.state, &mut tool.detail)
                    && end != TurnEnd::Stopped
                {
                    *background = true;
                } else {
                    tool.state = ToolState::Stopped;
                }
            });
        }
        chat.push(
            at,
            ChatBody::Turn {
                end,
                ms: at.saturating_sub(turn.at),
            },
        );
        // The server closes the permission requests and forms of a prompt when the prompt ends.
        self.asked.clear();
        chat.close_asks(|_| true);
    }

    fn is_latest(&self, prompt: &str) -> bool {
        self.turn
            .as_ref()
            .is_some_and(|turn| prompt.parse() == Ok(turn.prompt))
    }

    /// The call that a line of a live change makes: `/model`, `/effort` or `/mode` and its value.
    /// The server refuses a value that it does not offer, which the chat then shows. No mode turns
    /// back on the checks that the server started without.
    fn setting(&self, line: &str) -> Option<Value> {
        let conversation = self.conversation.clone()?;
        let (command, value) = changes(line)?;
        if command == "/mode" {
            return (!self.offers.unrestricted).then(|| {
                json!({
                    "tag": "mode",
                    "m": "session/set_mode",
                    "p": {"sessionId": conversation, "modeId": value},
                })
            });
        }
        let option = match command {
            "/model" => self.model_option(),
            _ => self.effort_option(),
        }?;
        Some(json!({
            "tag": "option",
            "m": "session/set_config_option",
            "p": {"sessionId": conversation, "configId": text(&option, "id"), "value": value},
        }))
    }

    /// A line typed in the terminal goes to the agent as a message, except a live change, which
    /// never reaches the model.
    fn typed(&mut self, chat: &mut Chat, event: &Value) {
        let line = text(event, "text").trim();
        if line.is_empty() {
            return;
        }
        if changes(line).is_none() {
            chat.queue(line.to_owned(), None, Vec::new());
        } else if let Some(call) = self.setting(line) {
            self.calls.push_back(call);
        }
    }

    /// What an open ask gets when the turn stops before the person answers it.
    fn cancelled(&self, ask: &str) -> Value {
        match self.asked.get(ask).map(|asked| &asked.asks) {
            Some(Asks::Form { .. }) => unanswered(FORM),
            _ => unanswered("session/request_permission"),
        }
    }
}

impl Agent for Antigravity {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) -> Vec<String> {
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        if matches!(text(event, "k"), "note" | "request" | "reply") {
            self.begin(chat, at);
        }
        let closed = match text(event, "k") {
            "hello" => self.hello(chat, event),
            "note" => self.note(chat, event, at),
            "request" => {
                self.request(chat, event);
                Vec::new()
            }
            "reply" => {
                self.reply(chat, event);
                Vec::new()
            }
            "typed" => {
                self.typed(chat, event);
                Vec::new()
            }
            "usage" => {
                self.plan = crate::agents::antigravity_plan(
                    event.get("usage").unwrap_or(&Value::Null),
                    crate::identity::now_ms(),
                );
                self.show_options(chat);
                Vec::new()
            }
            "interrupt" => {
                if let Some(command) = self.cancel() {
                    self.calls.push_back(command);
                }
                self.asked.clear();
                chat.close_asks(|_| true)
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
        self.writing = None;
        self.told = None;
        self.calls.clear();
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
        self.conversation.as_deref()
    }

    fn works_in(&self) -> TerminalFace {
        TerminalFace::Chat
    }

    fn retry(&mut self) {}

    fn has(&self, queued: &str) -> bool {
        self.turn
            .as_ref()
            .and_then(|turn| turn.handed.as_ref())
            .is_some_and(|handed| handed.queued.as_deref() == Some(queued))
    }

    fn decision(
        &mut self,
        ask: &str,
        answer: &ChatAnswer,
        by: Option<&ChatPerson>,
    ) -> Option<Value> {
        let options = match &self.asked.get(ask)?.asks {
            Asks::Form { fields } => {
                let content = match answer {
                    ChatAnswer::Answers { answers } => form_content(fields, answers),
                    ChatAnswer::Deny { .. } => serde_json::Map::new(),
                    ChatAnswer::Allow | ChatAnswer::Always | ChatAnswer::Plan { .. } => {
                        return None;
                    }
                };
                return Some(if content.is_empty() {
                    json!({"action": "decline"})
                } else {
                    json!({"action": "accept", "content": content})
                });
            }
            Asks::Permission { options } => options,
        };
        let chosen = |kind: &str| {
            options
                .iter()
                .find(|option| text(option, "kind") == kind)
                .and_then(|option| option.get("optionId"))
                .cloned()
        };
        let option = match answer {
            ChatAnswer::Allow => chosen("allow_once")?,
            ChatAnswer::Always => chosen("allow_always")?,
            ChatAnswer::Deny { text } => {
                // ACP rejection carries no reason field, so send refusal text as the next prompt.
                let reason = text
                    .as_deref()
                    .map(str::trim)
                    .filter(|words| !words.is_empty())
                    .map(|words| (words.to_owned(), by.cloned()));
                let option = chosen("reject_once")?;
                self.said = reason;
                option
            }
            ChatAnswer::Answers { .. } | ChatAnswer::Plan { .. } => return None,
        };
        Some(json!({"outcome": {"outcome": "selected", "optionId": option}}))
    }

    fn answered(&mut self, chat: &mut Chat, ask: &str, decision: &Value) -> bool {
        let Some(asked) = self.asked.remove(ask) else {
            return true;
        };
        chat.close_asks(|open| open.id == ask);
        match &asked.asks {
            Asks::Form { fields } => {
                let given = form_labels(fields, decision.get("content").unwrap_or(&Value::Null));
                let accepted = text(decision, "action") == "accept";
                chat.change_tool(&asked.item, |tool| {
                    tool.state = if accepted {
                        ToolState::Running
                    } else {
                        ToolState::Stopped
                    };
                    if let Some(ToolDetail::Question { answers, .. }) = &mut tool.detail {
                        *answers = given;
                    }
                });
            }
            Asks::Permission { options } => {
                let chosen = decision.pointer("/outcome/optionId");
                let refused = options
                    .iter()
                    .find(|option| Some(&option["optionId"]) == chosen)
                    .is_none_or(|option| text(option, "kind").starts_with("reject"));
                chat.change_tool(&asked.item, |tool| {
                    if tool.state == ToolState::Asking {
                        tool.state = if refused {
                            ToolState::Denied
                        } else {
                            ToolState::Running
                        };
                    }
                });
            }
        }
        self.show(chat);
        true
    }

    /// Sends the next message as soon as no question waits: a message while a turn runs steers
    /// that turn, once the chat shows the message before it.
    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        let mut commands = self.calls.drain(..).collect::<Vec<_>>();
        let steers = self
            .turn
            .as_ref()
            .is_none_or(|turn| turn.handed.is_none() && !turn.stopped);
        let ready = self.linked && !self.starting && chat.asks().is_empty() && steers;
        let (true, Some(conversation)) = (ready, self.conversation.clone()) else {
            return commands;
        };
        let next = self
            .said
            .take()
            .map(|(said, by)| (None, said, Vec::new(), by))
            .or_else(|| {
                let queued = chat.queued().first()?;
                Some((
                    Some(queued.id.clone()),
                    queued.said.clone(),
                    queued.pictured.clone(),
                    queued.by.clone(),
                ))
            });
        let Some((queued, said, paths, by)) = next else {
            return commands;
        };
        let (text, prompt, pictures) = self.prompt(said, &paths);
        self.sent += 1;
        commands.push(json!({
            "tag": format!("prompt:{}", self.sent),
            "m": "session/prompt",
            "p": {"sessionId": conversation, "prompt": prompt},
        }));
        let handed = Some(Handed {
            queued,
            text,
            by,
            pictures,
        });
        match &mut self.turn {
            Some(turn) => {
                turn.prompt = self.sent;
                turn.handed = handed;
            }
            None => {
                self.turn = Some(Turn {
                    at: crate::identity::now_ms(),
                    stopped: false,
                    prompt: self.sent,
                    handed,
                });
            }
        }
        commands
    }

    /// Cancels the turn and replies to any open permission request or form as cancelled, as
    /// required by ACP.
    fn stop(&mut self, chat: &Chat) -> Stop {
        let Some(command) = self.cancel() else {
            return Stop::Nothing;
        };
        if chat.asks().is_empty() {
            return Stop::Command(command);
        }
        self.calls.push_back(command);
        Stop::Decisions(
            chat.asks()
                .iter()
                .map(|ask| (ask.id.clone(), self.cancelled(&ask.id)))
                .collect(),
        )
    }

    fn change(&mut self, line: &str) -> Option<Value> {
        if !self.linked {
            return None;
        }
        self.setting(line)
    }
}

fn failed(chat: &mut Chat, event: &Value, at: u64) {
    let error = event
        .pointer("/e/message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    chat.push(
        at,
        ChatBody::Note {
            note: ChatNote::Failed {
                error: start_of(error, MOST_TARGET).to_owned(),
                text: event
                    .pointer("/e/data/message")
                    .or_else(|| event.pointer("/e/data"))
                    .and_then(Value::as_str)
                    .map_or_default(|data| start_of(data, MOST_TARGET).to_owned()),
            },
        },
    );
}

fn list_of(entries: &Value, key: &str) -> Vec<String> {
    entries
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
        .filter_map(|entry| {
            if key.is_empty() {
                entry
                    .as_str()
                    .map(|text| start_of(text, MOST_TARGET).to_owned())
            } else {
                words(entry, key)
            }
        })
        .collect()
}

/// The setting and the value of a line of a live change, such as `/mode auto`.
fn changes(line: &str) -> Option<(&str, &str)> {
    let (command, value) = line.trim().split_once(' ')?;
    let value = value.trim();
    (matches!(command, "/model" | "/effort" | "/mode") && !value.is_empty())
        .then_some((command, value))
}

/// The choices of a config option, also where the server sorts them into groups.
fn choices(option: &Value) -> impl Iterator<Item = &Value> {
    list(option, "options").flat_map(|entry| {
        if entry.get("value").is_some() {
            vec![entry]
        } else {
            list(entry, "options").collect()
        }
    })
}

fn offers(option: &Value, value: &str) -> bool {
    choices(option).any(|entry| text(entry, "value") == value)
}

/// What a request gets when its ask closes without the person's answer.
pub(super) fn unanswered(method: &str) -> Value {
    if method == FORM {
        json!({"action": "cancel"})
    } else {
        json!({"outcome": {"outcome": "cancelled"}})
    }
}

/// The questions of a form and how each one takes its answer. A form keeps the free answer to its
/// question `q1` in `q1_other`, and orders its questions by their numbers.
fn form_questions(schema: &Value) -> impl Iterator<Item = (ChatQuestion, Field)> {
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut keys = properties
        .keys()
        .filter(|key| !key.ends_with(OTHER))
        .cloned()
        .collect::<Vec<_>>();
    keys.sort_by_key(|key| {
        let digits = key.trim_start_matches(|letter: char| !letter.is_ascii_digit());
        (digits.parse::<u64>().unwrap_or(u64::MAX), key.clone())
    });
    keys.into_iter()
        .take(MOST_QUESTIONS)
        .filter_map(move |key| {
            let property = properties.get(&key)?;
            let multiple = text(property, "type") == "array";
            let shape = if multiple {
                property.get("items").unwrap_or(&Value::Null)
            } else {
                property
            };
            let choices = form_choices(shape);
            let other = format!("{key}{OTHER}");
            let question = ChatQuestion {
                question: start_of(
                    &words(property, "title").or_else(|| words(property, "description"))?,
                    MOST_TARGET * 2,
                )
                .to_owned(),
                header: String::new(),
                options: choices
                    .iter()
                    .map(|(label, _)| ChatOption {
                        label: label.clone(),
                        description: String::new(),
                    })
                    .collect(),
                multiple,
            };
            Some((
                question,
                Field {
                    other: properties.contains_key(&other).then_some(other),
                    key,
                    choices,
                    multiple,
                },
            ))
        })
}

fn form_choices(shape: &Value) -> Vec<(String, Value)> {
    let named = list(shape, "oneOf")
        .chain(list(shape, "anyOf"))
        .filter_map(|choice| {
            let value = choice.get("const")?.clone();
            let label = words(choice, "title").or_else(|| value.as_str().map(str::to_owned))?;
            Some((start_of(&label, MOST_TARGET).to_owned(), value))
        });
    let plain = list(shape, "enum").filter_map(|value| {
        Some((
            start_of(value.as_str()?, MOST_TARGET).to_owned(),
            value.clone(),
        ))
    });
    named.chain(plain).take(MOST_OPTIONS).collect()
}

/// The content of a form from the person's answers: each chosen label as its value, and words of
/// their own as the free answer of the question.
fn form_content(fields: &[Field], answers: &[Vec<String>]) -> serde_json::Map<String, Value> {
    let mut content = serde_json::Map::new();
    for (field, given) in fields.iter().zip(answers) {
        let value_of = |label: &String| {
            field
                .choices
                .iter()
                .find(|(choice, _)| choice == label)
                .map(|(_, value)| value.clone())
        };
        let values = given.iter().filter_map(value_of).collect::<Vec<_>>();
        let own = given
            .iter()
            .filter(|label| value_of(label).is_none())
            .map(|words| words.trim())
            .filter(|words| !words.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        if field.multiple && !values.is_empty() {
            content.insert(field.key.clone(), Value::Array(values));
        } else if let Some(value) = values.into_iter().next() {
            content.insert(field.key.clone(), value);
        }
        if own.is_empty() {
            continue;
        }
        if let Some(other) = &field.other {
            content.insert(other.clone(), Value::String(own));
        } else if field.choices.is_empty() {
            content.insert(field.key.clone(), Value::String(own));
        }
    }
    content
}

/// The answer to each question of a form, as the question's item in the chat shows it.
fn form_labels(fields: &[Field], content: &Value) -> Vec<String> {
    fields
        .iter()
        .map(|field| {
            let given = content.get(&field.key);
            let values = match given {
                Some(Value::Array(values)) => values.iter().collect(),
                Some(value) => vec![value],
                None => Vec::new(),
            };
            let mut labels = values
                .into_iter()
                .filter_map(|value| {
                    field
                        .choices
                        .iter()
                        .find(|(_, choice)| choice == value)
                        .map(|(label, _)| label.clone())
                })
                .collect::<Vec<_>>();
            if field.choices.is_empty() {
                labels.extend(
                    given
                        .and_then(Value::as_str)
                        .map(|words| start_of(words, MOST_TARGET).to_owned()),
                );
            }
            labels.extend(field.other.as_ref().and_then(|other| words(content, other)));
            labels.join(", ")
        })
        .collect()
}

/// Strips the metadata header (timing and exit code) Antigravity prepends to command output.
fn command_output(printed: &str) -> String {
    let printed = printed
        .split_once("\nCommand output:\n")
        .map_or(printed, |(_, output)| output);
    printed.replace("\r\n", "\n").trim_end().to_owned()
}

/// A picture file as an image of a prompt, which carries the picture itself.
fn image(file: &str) -> Option<Value> {
    let picture = Picture::new(std::fs::read(file).ok()?.into()).ok()?;
    Some(json!({
        "type": "image",
        "mimeType": picture.format.media_type(),
        "data": base64::engine::general_purpose::STANDARD.encode(&picture.bytes),
    }))
}

fn content_text(update: &Value) -> Option<&str> {
    let content = update.get("content")?;
    (text(content, "type") == "text").then(|| text(content, "text"))
}

fn described(update: &Value) -> ChatTool {
    let kind = match (text(update, "name"), text(update, "kind")) {
        (ASK_QUESTION, _) => ToolKind::Question,
        (INVOKE_SUBAGENT, _) => ToolKind::Agent,
        (_, "read") => ToolKind::Read,
        (_, "edit" | "delete" | "move") => ToolKind::Edit,
        (_, "search") => ToolKind::Search,
        (_, "execute") => ToolKind::Command,
        (_, "fetch") => ToolKind::Web,
        _ => ToolKind::Other,
    };
    let input = update.get("rawInput").unwrap_or(&Value::Null);
    ChatTool {
        name: words(update, "name").unwrap_or_else(|| text(update, "kind").to_owned()),
        kind,
        state: ToolState::Preparing,
        target: String::new(),
        detail: match kind {
            ToolKind::Command => Some(ToolDetail::Command {
                command: String::new(),
                output: String::new(),
                background: false,
            }),
            ToolKind::Agent => Some(ToolDetail::Agent {
                name: start_of(text(input, "TypeName"), MOST_TARGET).to_owned(),
                steps: 0,
                doing: None,
                said: String::new(),
            }),
            _ => None,
        },
        ms: None,
        pictures: Vec::new(),
    }
}

/// The pictures of a tool call's content, when the update carries its content: those that it gave
/// the agent, and those that it addresses to the person alone.
fn pictures_of(update: &Value) -> (Option<Vec<ChatPicture>>, Vec<ChatPicture>) {
    let Some(content) = update.get("content").and_then(Value::as_array) else {
        return (None, Vec::new());
    };
    let (for_person, looked_at): (Vec<_>, Vec<_>) = content
        .iter()
        .filter(|part| text(part, "type") == "content")
        .map(|part| &part["content"])
        .filter(|block| text(block, "type") == "image")
        .map(|block| {
            let audience = list(&block["annotations"], "audience")
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            let alone = audience.contains(&"user") && !audience.contains(&"assistant");
            (alone, pictures::of(block).unwrap_or_default())
        })
        .partition(|(alone, _)| *alone);
    let pictures = |shown: Vec<(bool, ChatPicture)>| {
        shown
            .into_iter()
            .map(|(_, picture)| picture)
            .collect::<Vec<_>>()
    };
    (Some(pictures(looked_at)), pictures(for_person))
}

/// Applies incremental `tool_call_update` fields (ACP only sends changed fields). Preserves
/// `Denied` when the agent follows up with `"failed"`, and marks non-zero exit codes as `Failed`
/// even when the tool call status is `"completed"`.
fn news(tool: &mut ChatTool, update: &Value, places: &Places) {
    let input = update.get("rawInput").unwrap_or(&Value::Null);
    let output = update.get("rawOutput").unwrap_or(&Value::Null);
    let exited = output.get("exit_code").and_then(Value::as_i64);
    tool.state = match text(update, "status") {
        "pending" => ToolState::Preparing,
        "in_progress" => ToolState::Running,
        "completed" if exited.is_some_and(|code| code != 0) => ToolState::Failed,
        "completed" => ToolState::Done,
        "failed" if tool.state == ToolState::Denied => ToolState::Denied,
        "failed" => ToolState::Failed,
        _ => tool.state,
    };
    let command = words(input, "CommandLine");
    let place = list(update, "locations")
        .find_map(|location| words(location, "path"))
        .map(|path| places.file(&path));
    let subject = command
        .clone()
        .or(place)
        .or_else(|| words(input, "query"))
        .or_else(|| words(input, "Role"))
        .or_else(|| list(input, "questions").find_map(|question| words(question, "question")))
        .or_else(|| words(update, "title"));
    if let Some(subject) = subject {
        start_of(&subject, MOST_TARGET).clone_into(&mut tool.target);
    }
    let printed = output
        .get("output")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            let texts = list(update, "content")
                .filter(|content| text(content, "type") == "content")
                .filter_map(|content| content.pointer("/content/text").and_then(Value::as_str))
                .collect::<Vec<_>>();
            (!texts.is_empty()).then(|| texts.join("\n"))
        })
        .map(|printed| command_output(&printed));
    let change = list(update, "content")
        .filter(|content| text(content, "type") == "diff")
        .map(|content| {
            let old = content.get("oldText").and_then(Value::as_str);
            let new = text(content, "newText");
            (
                text(content, "path").to_owned(),
                old.map_or_else(|| diff::written(new), |old| diff::between(old, new)),
            )
        })
        .reduce(|(path, first), (_, next)| (path, first.then(next)));
    match &mut tool.detail {
        Some(ToolDetail::Command {
            command: shown,
            output,
            ..
        }) => {
            if let Some(command) = command {
                start_of(&command, MOST_OUTPUT).clone_into(shown);
            }
            if let Some(printed) = printed {
                *output = ends_of(&printed, MOST_OUTPUT);
            }
        }
        Some(ToolDetail::Agent { said, .. }) => {
            if let Some(printed) = printed {
                *said = ends_of(&printed, MOST_TEXT);
            }
        }
        Some(ToolDetail::Question { .. }) => {}
        detail => {
            if let Some((path, lines)) = change {
                if tool.kind == ToolKind::Edit && lines.removed == 0 {
                    tool.kind = ToolKind::Write;
                }
                *detail = Some(lines.detail(path));
            } else if let Some(printed) = printed.filter(|printed| !printed.trim().is_empty()) {
                *detail = Some(ToolDetail::Output {
                    text: ends_of(&printed, MOST_TEXT),
                });
            }
        }
    }
}

pub(super) fn ask_name(request: &Value) -> Option<String> {
    match request {
        Value::Number(number) => Some(format!("r{number}")),
        Value::String(name) if !name.is_empty() => Some(format!("r{name}")),
        _ => None,
    }
}
