use std::{collections::HashSet, fmt::Write as _, path::Path};

use serde_json::{Value, json};
use uuid::Uuid;

use super::process::Framing;
use crate::agents::Agent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Event {
    Conversation(String),
    SessionMissing,
    TextDelta {
        block: String,
        text: String,
    },
    TextDone {
        block: String,
        text: String,
    },
    ReasoningDelta {
        block: String,
        text: String,
    },
    ReasoningDone {
        block: String,
        text: String,
    },
    ToolStart {
        id: String,
        name: String,
        input: Value,
    },
    ToolEnd {
        id: String,
        failed: bool,
        output: String,
    },
    TurnEnd {
        failed: bool,
        message: Option<String>,
    },
    Reply(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Launch {
    pub arguments: Vec<String>,
    pub framing: Framing,
    pub variables: Vec<(String, String)>,
    pub input: Option<String>,
    pub initial: Vec<String>,
}

pub(super) struct Choice<'a> {
    pub conversation: Option<&'a str>,
    pub resume: bool,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub system_prompt: &'a str,
    pub directory: &'a Path,
}

pub(super) enum Adapter {
    Claude(Claude),
    Codex(Codex),
    Copilot(Copilot),
}

impl Adapter {
    pub(super) fn new(agent: Agent) -> Option<Self> {
        match agent {
            Agent::Claude => Some(Self::Claude(Claude::default())),
            Agent::Codex => Some(Self::Codex(Codex::default())),
            Agent::Copilot => Some(Self::Copilot(Copilot::default())),
            _ => None,
        }
    }

    pub(super) const fn setting_up(&self) -> bool {
        matches!(self, Self::Copilot(copilot) if copilot.setup_id.is_some())
    }

    pub(super) const fn per_turn(&self) -> bool {
        matches!(self, Self::Codex(_))
    }

    pub(super) fn launch(&mut self, choice: &Choice<'_>, message: Option<&str>) -> Launch {
        match self {
            Self::Claude(_) => Claude::launch(choice, message),
            Self::Codex(_) => Codex::launch(choice, message.unwrap_or_default()),
            Self::Copilot(copilot) => copilot.launch(choice, message),
        }
    }

    pub(super) fn message(&mut self, text: &str) -> Option<String> {
        match self {
            Self::Claude(_) => Some(claude_user_message(text)),
            Self::Codex(_) => None,
            Self::Copilot(copilot) => copilot.message(text),
        }
    }

    pub(super) fn interrupt(&mut self) -> Option<String> {
        match self {
            Self::Claude(_) => Some(
                json!({"type":"control_request","request_id":Uuid::now_v7().to_string(),"request":{"subtype":"interrupt"}})
                    .to_string(),
            ),
            Self::Codex(_) => None,
            Self::Copilot(copilot) => copilot.interrupt(),
        }
    }

    pub(super) fn parse(&mut self, line: &str) -> Vec<Event> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        match self {
            Self::Claude(claude) => claude.parse(&value),
            Self::Codex(codex) => codex.parse(&value),
            Self::Copilot(copilot) => copilot.parse(&value),
        }
    }

    pub(super) fn ended(&mut self) -> Option<Event> {
        match self {
            Self::Claude(_) | Self::Copilot(_) => None,
            Self::Codex(codex) => codex.ended(),
        }
    }
}

fn claude_user_message(text: &str) -> String {
    json!({"type":"user","message":{"role":"user","content":text}}).to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Thinking,
}

struct Block {
    message: String,
    index: u64,
    id: String,
    kind: Kind,
}

#[derive(Default)]
pub(super) struct Claude {
    message: Option<String>,
    open: Vec<Block>,
    finished: u64,
}

impl Claude {
    fn launch(choice: &Choice<'_>, message: Option<&str>) -> Launch {
        let mut arguments = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-mode",
            "bypassPermissions",
            "--permission-prompts",
            "host",
            "--name",
            "Dosi",
        ]
        .map(str::to_owned)
        .to_vec();
        if let Some(conversation) = choice.conversation {
            arguments.push(
                if choice.resume {
                    "--resume"
                } else {
                    "--session-id"
                }
                .to_owned(),
            );
            arguments.push(conversation.to_owned());
        }
        if let Some(model) = choice.model {
            arguments.extend(["--model".to_owned(), model.to_owned()]);
        }
        if let Some(effort) = choice.effort {
            arguments.extend(["--effort".to_owned(), effort.to_owned()]);
        }
        if !choice.system_prompt.is_empty() {
            arguments.extend([
                "--append-system-prompt".to_owned(),
                choice.system_prompt.to_owned(),
                "--system-prompt-snapshot".to_owned(),
                "off".to_owned(),
            ]);
        }
        Launch {
            arguments,
            framing: Framing::Lines,
            variables: Vec::new(),
            input: None,
            initial: message.map(claude_user_message).into_iter().collect(),
        }
    }

    fn parse(&mut self, value: &Value) -> Vec<Event> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        match value.get("type").and_then(Value::as_str) {
            Some("system") if value.get("subtype").and_then(Value::as_str) == Some("init") => {
                text("session_id")
                    .map(Event::Conversation)
                    .into_iter()
                    .collect()
            }
            Some("stream_event") => self.stream(value.get("event").unwrap_or_default()),
            Some("assistant") => self.assistant(value.get("message").unwrap_or_default()),
            Some("user") => results(value.pointer("/message/content")),
            Some("result") => {
                let failed = value.get("is_error").and_then(Value::as_bool) == Some(true)
                    || value
                        .get("subtype")
                        .and_then(Value::as_str)
                        .is_some_and(|subtype| subtype != "success");
                self.open.clear();
                vec![Event::TurnEnd {
                    failed,
                    message: failed.then(|| text("result")).flatten(),
                }]
            }
            Some("control_request") => vec![Event::Reply(answer(value))],
            _ => Vec::new(),
        }
    }

    fn stream(&mut self, event: &Value) -> Vec<Event> {
        let index = event
            .get("index")
            .and_then(Value::as_u64)
            .unwrap_or_default();
        match event.get("type").and_then(Value::as_str) {
            Some("message_start") => {
                self.message = event
                    .pointer("/message/id")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                Vec::new()
            }
            Some("content_block_start") => {
                let kind = match event.pointer("/content_block/type").and_then(Value::as_str) {
                    Some("text") => Kind::Text,
                    Some("thinking") => Kind::Thinking,
                    _ => return Vec::new(),
                };
                if let Some(message) = self.message.clone() {
                    self.open.push(Block {
                        id: format!("{message}:{index}"),
                        message,
                        index,
                        kind,
                    });
                }
                Vec::new()
            }
            Some("content_block_delta") => {
                let Some(block) = self.open.iter().find(|block| {
                    Some(&block.message) == self.message.as_ref() && block.index == index
                }) else {
                    return Vec::new();
                };
                let id = block.id.clone();
                match event.pointer("/delta/type").and_then(Value::as_str) {
                    Some("text_delta") => delta(event, "/delta/text")
                        .map(|text| Event::TextDelta { block: id, text })
                        .into_iter()
                        .collect(),
                    Some("thinking_delta") => delta(event, "/delta/thinking")
                        .map(|text| Event::ReasoningDelta { block: id, text })
                        .into_iter()
                        .collect(),
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    fn assistant(&mut self, message: &Value) -> Vec<Event> {
        let id = message
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut events = Vec::new();
        for content in message
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let field = |key: &str| {
                content
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            match content.get("type").and_then(Value::as_str) {
                Some("text") => events.push(Event::TextDone {
                    block: self.finish(&id, Kind::Text),
                    text: field("text"),
                }),
                Some("thinking") => events.push(Event::ReasoningDone {
                    block: self.finish(&id, Kind::Thinking),
                    text: field("thinking"),
                }),
                Some("tool_use") => events.push(Event::ToolStart {
                    id: field("id"),
                    name: field("name"),
                    input: content.get("input").cloned().unwrap_or_default(),
                }),
                _ => {}
            }
        }
        events
    }

    fn finish(&mut self, message: &str, kind: Kind) -> String {
        if let Some(position) = self
            .open
            .iter()
            .position(|block| block.message == message && block.kind == kind)
        {
            return self.open.remove(position).id;
        }
        self.finished += 1;
        format!("{message}:{}", self.finished)
    }
}

fn delta(event: &Value, pointer: &str) -> Option<String> {
    event
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn results(content: Option<&Value>) -> Vec<Event> {
    content
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
        .map(|block| Event::ToolEnd {
            id: block
                .get("tool_use_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            failed: block.get("is_error").and_then(Value::as_bool) == Some(true),
            output: plain(block.get("content")),
        })
        .collect()
}

fn plain(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn answer(request: &Value) -> String {
    let id = request.get("request_id").cloned().unwrap_or_default();
    let body = request.get("request").unwrap_or_default();
    let response = if body.get("subtype").and_then(Value::as_str) == Some("can_use_tool") {
        json!({"subtype":"success","request_id":id,"response":{"behavior":"allow","updatedInput":body.get("input").cloned().unwrap_or_else(|| json!({}))}})
    } else {
        json!({"subtype":"error","request_id":id,"error":"Kodosi does not answer this request."})
    };
    json!({"type":"control_response","response":response}).to_string()
}

#[derive(Default)]
pub(super) struct Codex {
    started: HashSet<String>,
    problem: Option<String>,
    finished: bool,
}

impl Codex {
    fn launch(choice: &Choice<'_>, message: &str) -> Launch {
        let mut arguments = vec!["exec".to_owned()];
        if let Some(conversation) = choice.conversation.filter(|_| choice.resume) {
            arguments.extend(["resume".to_owned(), conversation.to_owned()]);
        }
        arguments.extend(
            [
                "--json",
                "--skip-git-repo-check",
                "--dangerously-bypass-approvals-and-sandbox",
            ]
            .map(str::to_owned),
        );
        if let Some(model) = choice.model {
            arguments.extend(["-m".to_owned(), model.to_owned()]);
        }
        if let Some(effort) = choice.effort {
            arguments.extend(["-c".to_owned(), format!("model_reasoning_effort={effort}")]);
        }
        if !choice.system_prompt.is_empty() {
            arguments.extend([
                "-c".to_owned(),
                format!(
                    "developer_instructions={}",
                    toml_string(choice.system_prompt)
                ),
            ]);
        }
        arguments.push("-".to_owned());
        Launch {
            arguments,
            framing: Framing::Lines,
            variables: Vec::new(),
            input: Some(message.to_owned()),
            initial: Vec::new(),
        }
    }

    fn parse(&mut self, value: &Value) -> Vec<Event> {
        let text = |pointer: &str| {
            value
                .pointer(pointer)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        match value.get("type").and_then(Value::as_str) {
            Some("thread.started") => text("/thread_id")
                .map(Event::Conversation)
                .into_iter()
                .collect(),
            Some("item.started") => self.item(value.get("item").unwrap_or_default(), false),
            Some("item.completed") => self.item(value.get("item").unwrap_or_default(), true),
            Some("turn.completed") => {
                self.finished = true;
                vec![Event::TurnEnd {
                    failed: false,
                    message: None,
                }]
            }
            Some("turn.failed") => {
                self.finished = true;
                vec![Event::TurnEnd {
                    failed: true,
                    message: text("/error/message").or_else(|| self.problem.take()),
                }]
            }
            Some("error") => {
                self.problem = text("/message");
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn ended(&mut self) -> Option<Event> {
        (!self.finished).then(|| Event::TurnEnd {
            failed: true,
            message: self.problem.take(),
        })
    }

    fn item(&mut self, item: &Value, completed: bool) -> Vec<Event> {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let text = |key: &str| {
            item.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let (name, input) = match item.get("type").and_then(Value::as_str) {
            Some("agent_message") if completed => {
                return vec![Event::TextDone {
                    block: id,
                    text: text("text"),
                }];
            }
            Some("reasoning") if completed => {
                return vec![Event::ReasoningDone {
                    block: id,
                    text: text("text"),
                }];
            }
            Some("command_execution") => (
                "shell".to_owned(),
                json!({"command":super::receipt::unwrap_shell(&text("command"))}),
            ),
            Some("file_change") => ("edit".to_owned(), json!({"changes":item.get("changes")})),
            Some("web_search") => ("web_search".to_owned(), json!({"query":text("query")})),
            Some("mcp_tool_call") => (
                format!("mcp__{}__{}", text("server"), text("tool")),
                item.get("arguments").cloned().unwrap_or_default(),
            ),
            Some("todo_list") => ("plan".to_owned(), Value::Null),
            Some("error") if completed => {
                self.problem = Some(text("message"));
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        let mut events = Vec::new();
        if self.started.insert(id.clone()) {
            events.push(Event::ToolStart {
                id: id.clone(),
                name,
                input,
            });
        }
        if completed {
            let failed = item.get("status").and_then(Value::as_str) == Some("failed")
                || item
                    .get("exit_code")
                    .and_then(Value::as_i64)
                    .is_some_and(|code| code != 0);
            events.push(Event::ToolEnd {
                id,
                failed,
                output: text("aggregated_output"),
            });
        }
        events
    }
}

fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[derive(Default)]
pub(super) struct Copilot {
    next_id: u64,
    session_id: Option<String>,
    setup_id: Option<u64>,
    setup_resuming: bool,
    setup_sent_effort: bool,
    setup_params: Value,
    pending_prompt: Option<String>,
    send_id: Option<u64>,
    in_turn: bool,
    open_reasonings: HashSet<String>,
}

impl Copilot {
    fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn launch(&mut self, choice: &Choice<'_>, message: Option<&str>) -> Launch {
        let mut params = serde_json::Map::new();
        if let Some(conversation) = choice.conversation {
            params.insert("sessionId".to_owned(), json!(conversation));
        }
        params.insert(
            "workingDirectory".to_owned(),
            json!(choice.directory.to_string_lossy()),
        );
        params.insert("streaming".to_owned(), json!(true));
        params.insert("requestPermission".to_owned(), json!(false));
        params.insert("requestUserInput".to_owned(), json!(false));
        if let Some(model) = choice.model {
            params.insert("model".to_owned(), json!(model));
        }
        if let Some(effort) = choice.effort {
            params.insert("reasoningEffort".to_owned(), json!(effort));
        }
        if !choice.system_prompt.is_empty() {
            params.insert(
                "systemMessage".to_owned(),
                json!({"mode": "append", "content": choice.system_prompt}),
            );
        }
        self.setup_params = Value::Object(params);
        self.setup_resuming = choice.resume && choice.conversation.is_some();
        self.setup_sent_effort = choice.effort.is_some();
        self.pending_prompt = message.map(str::to_owned);
        let req = self.setup_request();
        Launch {
            arguments: crate::agents::server::COPILOT_SERVER
                .iter()
                .copied()
                .chain(["--yolo"])
                .map(str::to_owned)
                .collect(),
            framing: Framing::ContentLength,
            variables: vec![("COPILOT_AUTO_UPDATE".to_owned(), "false".to_owned())],
            input: None,
            initial: vec![req],
        }
    }

    fn setup_request(&mut self) -> String {
        let id = self.alloc_id();
        self.setup_id = Some(id);
        let method = if self.setup_resuming {
            "session.resume"
        } else {
            "session.create"
        };
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": self.setup_params,
        })
        .to_string()
    }

    fn message(&mut self, text: &str) -> Option<String> {
        let sid = self.session_id.clone()?;
        let id = self.alloc_id();
        self.send_id = Some(id);
        self.in_turn = true;
        self.open_reasonings.clear();
        Some(
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "session.send",
                "params": {
                    "sessionId": sid,
                    "prompt": text,
                }
            })
            .to_string(),
        )
    }

    fn interrupt(&mut self) -> Option<String> {
        let sid = self.session_id.clone()?;
        let id = self.alloc_id();
        Some(
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "session.abort",
                "params": { "sessionId": sid }
            })
            .to_string(),
        )
    }

    fn parse(&mut self, value: &Value) -> Vec<Event> {
        if let Some(method) = value.get("method").and_then(Value::as_str) {
            if let Some(id) = value.get("id") {
                return vec![Event::Reply(copilot_server_reply(id, method))];
            }
            if method == "session.event" {
                return self.session_event(value.get("params").unwrap_or(&Value::Null));
            }
            return Vec::new();
        }
        let Some(id) = value.get("id").and_then(Value::as_u64) else {
            return Vec::new();
        };
        if Some(id) == self.setup_id {
            self.setup_id = None;
            return self.setup_response(value);
        }
        if Some(id) == self.send_id {
            self.send_id = None;
            if let Some(error) = value.get("error") {
                self.in_turn = false;
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                return vec![Event::TurnEnd {
                    failed: true,
                    message,
                }];
            }
        }
        Vec::new()
    }

    fn setup_response(&mut self, value: &Value) -> Vec<Event> {
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Copilot CLI failed to start a session.");
            let lower = message.to_ascii_lowercase();
            // Models that do not support reasoningEffort reject session.create/resume when it is set.
            if self.setup_sent_effort && lower.contains("reasoning effort") {
                if let Some(params) = self.setup_params.as_object_mut() {
                    params.remove("reasoningEffort");
                }
                self.setup_sent_effort = false;
                return vec![Event::Reply(self.setup_request())];
            }
            if self.setup_resuming
                && (lower.contains("session not found")
                    || lower.contains("failed to load session")
                    || lower.contains("no conversation found"))
            {
                self.pending_prompt = None;
                return vec![Event::SessionMissing];
            }
            self.pending_prompt = None;
            return vec![Event::TurnEnd {
                failed: true,
                message: Some(message.to_owned()),
            }];
        }
        let Some(sid) = value
            .pointer("/result/sessionId")
            .and_then(Value::as_str)
            .filter(|sid| !sid.trim().is_empty())
        else {
            self.pending_prompt = None;
            return vec![Event::TurnEnd {
                failed: true,
                message: None,
            }];
        };
        self.session_id = Some(sid.to_owned());
        let mut events = vec![Event::Conversation(sid.to_owned())];
        if let Some(prompt) = self.pending_prompt.take()
            && let Some(line) = self.message(&prompt)
        {
            events.push(Event::Reply(line));
        }
        events
    }

    fn session_event(&mut self, params: &Value) -> Vec<Event> {
        if !self.in_turn {
            return Vec::new();
        }
        if let (Some(expected), Some(actual)) = (
            self.session_id.as_deref(),
            params.get("sessionId").and_then(Value::as_str),
        ) && expected != actual
        {
            return Vec::new();
        }
        let event = params.get("event").unwrap_or(&Value::Null);
        if ["agentId", "agent"].iter().any(|key| {
            event
                .get(key)
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty())
        }) {
            return Vec::new();
        }
        let data = event.get("data").unwrap_or(&Value::Null);
        let kind = event.get("type").and_then(Value::as_str);
        // Copilot can stream candidates from several models before it selects a reply.
        if matches!(
            kind,
            Some("assistant.message_delta" | "assistant.reasoning_delta" | "assistant.reasoning")
        ) && let Some(fusion) = data.get("fusion").filter(|value| !value.is_null())
            && fusion["commitId"].as_str().is_none_or(str::is_empty)
        {
            return Vec::new();
        }
        // The message and public summary ID spaces can overlap.
        let field = |key: &str| data[key].as_str().unwrap_or_default();
        match kind {
            Some("assistant.message_delta" | "assistant.message") => {
                let id = field("messageId");
                let done = kind == Some("assistant.message");
                let content = field(if done { "content" } else { "deltaContent" });
                if id.is_empty() || content.is_empty() {
                    return Vec::new();
                }
                let block = format!("message:{id}");
                let text = content.to_owned();
                vec![if done {
                    Event::TextDone { block, text }
                } else {
                    Event::TextDelta { block, text }
                }]
            }
            Some("assistant.reasoning_delta" | "assistant.reasoning") => {
                let id = field("reasoningId");
                let done = kind == Some("assistant.reasoning");
                let content = field(if done { "content" } else { "deltaContent" });
                let had = done && self.open_reasonings.remove(id);
                if id.is_empty() || (content.is_empty() && !had) {
                    return Vec::new();
                }
                let block = format!("summary:{id}");
                let text = content.to_owned();
                vec![if done {
                    Event::ReasoningDone { block, text }
                } else {
                    if !self.open_reasonings.contains(id) {
                        self.open_reasonings.insert(id.to_owned());
                    }
                    Event::ReasoningDelta { block, text }
                }]
            }
            Some("tool.execution_start") => {
                let id = field("toolCallId").to_owned();
                if id.is_empty() {
                    return Vec::new();
                }
                let mcp_tool = field("mcpToolName");
                let name = if !mcp_tool.is_empty() {
                    let server = non_empty(data, "mcpServerDisplayName")
                        .or_else(|| non_empty(data, "mcpServerName"))
                        .unwrap_or_else(|| "mcp".to_owned());
                    format!("mcp__{server}__{mcp_tool}")
                } else {
                    field("toolName").to_owned()
                };
                let input = data.get("arguments").cloned().unwrap_or(Value::Null);
                vec![Event::ToolStart { id, name, input }]
            }
            Some("tool.execution_complete") => {
                let id = field("toolCallId").to_owned();
                if id.is_empty() {
                    return Vec::new();
                }
                let failed = data.get("success").and_then(Value::as_bool) != Some(true);
                let result = data.get("result").unwrap_or(&Value::Null);
                let output = non_empty(result, "detailedContent")
                    .or_else(|| non_empty(result, "content"))
                    .or_else(|| {
                        data.pointer("/error/message")
                            .and_then(Value::as_str)
                            .filter(|text| !text.is_empty())
                            .map(str::to_owned)
                    })
                    .unwrap_or_default();
                vec![Event::ToolEnd { id, failed, output }]
            }
            Some("session.error") => {
                self.in_turn = false;
                self.send_id = None;
                let message = non_empty(data, "message").or_else(|| non_empty(data, "errorType"));
                vec![Event::TurnEnd {
                    failed: true,
                    message,
                }]
            }
            Some("session.idle") => {
                self.in_turn = false;
                self.send_id = None;
                vec![Event::TurnEnd {
                    failed: false,
                    message: None,
                }]
            }
            _ => Vec::new(),
        }
    }
}

fn non_empty(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn copilot_server_reply(id: &Value, method: &str) -> String {
    if method == "permission.request" {
        json!({"jsonrpc": "2.0", "id": id, "result": {"kind": "approved"}}).to_string()
    } else {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": "Kodosi does not answer this request."}
        })
        .to_string()
    }
}
