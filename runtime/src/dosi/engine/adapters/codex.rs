//! Dosi has a private Codex app-server on stdio. Only events from the thread and turn
//! that answered our requests belong to the conversation.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::{Adapter, Choice, Event, Framing, Launch, owned, some_text, text};
use crate::{
    agents::server::{CODEX_SERVER, codex_hello},
    chat::{codex_command, codex_message_visible},
};

#[derive(Default)]
pub(super) struct Codex {
    state: State,
    request: u64,
    thread: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    problem: Option<String>,
    tools: HashSet<String>,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    /// The request for a thread waits for initialization.
    Hello(String),
    Opening,
    Starting,
    Active(String),
}

impl Adapter for Codex {
    fn launch(&mut self, choice: &Choice<'_>) -> Launch {
        self.thread = choice
            .conversation
            .filter(|_| choice.resume)
            .map(str::to_owned);
        self.model = choice.model.map(str::to_owned);
        self.effort = choice.effort.map(str::to_owned);
        let mut params = json!({
            "cwd":choice.directory.to_string_lossy(),
            "approvalPolicy":"never", "sandbox":"danger-full-access",
            "developerInstructions":choice.system_prompt, "model":self.model
        });
        let method = if let Some(thread) = &self.thread {
            params["threadId"] = json!(thread);
            params["excludeTurns"] = json!(true);
            "thread/resume"
        } else {
            "thread/start"
        };
        self.state = State::Hello(self.call(method, params));
        Launch {
            arguments: owned(CODEX_SERVER),
            framing: Framing::Lines,
            variables: Vec::new(),
            first: Some(codex_hello().to_string()),
        }
    }

    fn sets_up(&self) -> bool {
        matches!(self.state, State::Hello(_) | State::Opening)
    }

    fn awaiting_receipt(&self) -> bool {
        matches!(self.state, State::Starting)
    }

    fn message(&mut self, text: &str) -> Option<String> {
        if !matches!(self.state, State::Idle) {
            return None;
        }
        let params = json!({
            "threadId":self.thread.as_deref()?,
            "input":[{"type":"text","text":text}],
            "model":self.model, "effort":self.effort
        });
        self.problem = None;
        self.tools.clear();
        self.state = State::Starting;
        Some(self.call("turn/start", params))
    }

    fn interrupt(&mut self) -> Option<String> {
        let State::Active(turn) = &self.state else {
            return None;
        };
        let params = json!({"threadId":self.thread, "turnId":turn});
        Some(self.call("turn/interrupt", params))
    }

    fn problem(&mut self) -> Option<String> {
        self.problem.take()
    }

    fn parse(&mut self, said: &Value) -> Vec<Event> {
        let Some(method) = said["method"].as_str() else {
            return self.answer(said);
        };
        if let Some(id) = said.get("id") {
            // Dosi has no interactive CLI to handle server-initiated requests.
            let error = json!({"code":-32601,"message":"Unsupported request"});
            return vec![Event::Reply(json!({"id":id,"error":error}).to_string())];
        }
        let State::Active(turn) = &self.state else {
            return Vec::new();
        };
        let params = &said["params"];
        if params["threadId"].as_str() != self.thread.as_deref() {
            return Vec::new();
        }
        if method == "turn/completed" && params["turn"]["id"] == *turn {
            let result = &params["turn"];
            let failed = !matches!(result["status"].as_str(), Some("completed" | "interrupted"));
            let problem = some_text(&result["error"]["message"]).or(self.problem.take());
            self.state = State::Idle;
            return vec![Event::TurnEnd {
                failed,
                problem: problem.filter(|_| failed),
            }];
        }
        if params["turnId"] != *turn {
            return Vec::new();
        }
        match method {
            "item/agentMessage/delta" | "item/reasoning/summaryTextDelta" => {
                let thought = method != "item/agentMessage/delta";
                let Some(block) = some_text(&params["itemId"]) else {
                    return Vec::new();
                };
                vec![Event::Words {
                    block,
                    text: text(&params["delta"]),
                    thought,
                    done: false,
                }]
            }
            "item/started" | "item/completed" => {
                self.item(&params["item"], method == "item/completed")
            }
            "error" if params["willRetry"] != true => {
                self.problem = some_text(&params["error"]["message"]);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

impl Codex {
    fn call(&mut self, method: &str, params: Value) -> String {
        self.request += 1;
        json!({"id":self.request,"method":method,"params":params}).to_string()
    }

    fn answer(&mut self, said: &Value) -> Vec<Event> {
        let expected = match self.state {
            State::Hello(_) => 0,
            State::Opening | State::Starting => self.request,
            State::Idle | State::Active(_) => return Vec::new(),
        };
        if said["id"].as_u64() != Some(expected) {
            return Vec::new();
        }
        let result = &said["result"];
        let problem = some_text(&said["error"]["message"]);
        if result.is_null() {
            // Only a missing thread, before turn/start, is safe to retry.
            if matches!(self.state, State::Opening)
                && self.thread.is_some()
                && problem.as_deref().is_some_and(|s| {
                    s.contains("no rollout found for thread id") || s.contains("thread not found")
                })
            {
                return vec![Event::ConversationLost];
            }
            return vec![Event::TurnEnd {
                failed: true,
                problem,
            }];
        }
        match std::mem::take(&mut self.state) {
            State::Hello(open) => {
                self.state = State::Opening;
                vec![
                    Event::Reply(json!({"method":"initialized"}).to_string()),
                    Event::Reply(open),
                ]
            }
            State::Opening => {
                let id = some_text(&result["thread"]["id"]);
                if let Some(id) = id.filter(|id| self.thread.as_ref().is_none_or(|old| id == old)) {
                    self.thread = Some(id.clone());
                    return vec![Event::Conversation(id)];
                }
                vec![Event::TurnEnd {
                    failed: true,
                    problem: None,
                }]
            }
            State::Starting => {
                if let Some(id) = some_text(&result["turn"]["id"]) {
                    self.state = State::Active(id);
                    return Vec::new();
                }
                vec![Event::TurnEnd {
                    failed: true,
                    problem: None,
                }]
            }
            State::Idle | State::Active(_) => Vec::new(),
        }
    }

    fn item(&mut self, item: &Value, done: bool) -> Vec<Event> {
        let Some(id) = some_text(&item["id"]) else {
            return Vec::new();
        };
        match item["type"].as_str().unwrap_or_default() {
            "agentMessage" => {
                let blank = item["text"].as_str().is_some_and(|s| s.trim().is_empty());
                if !codex_message_visible(item) || (done && blank) {
                    return vec![Event::Retract { block: id }];
                }
                if !done {
                    return Vec::new();
                }
                vec![Event::Words {
                    block: id,
                    text: text(&item["text"]),
                    thought: false,
                    done,
                }]
            }
            // Only the public summary is displayable, never raw reasoning content.
            "reasoning" if done => {
                let summary = item["summary"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                vec![Event::Words {
                    block: id,
                    text: summary,
                    thought: true,
                    done,
                }]
            }
            "commandExecution" | "fileChange" | "webSearch" | "mcpToolCall" | "plan" => {
                self.tool(item, id, done)
            }
            _ => Vec::new(),
        }
    }

    fn tool(&mut self, item: &Value, id: String, done: bool) -> Vec<Event> {
        let mut events = Vec::new();
        if self.tools.insert(id.clone()) {
            let (name, input) = match item["type"].as_str().unwrap_or_default() {
                "commandExecution" => {
                    let command = codex_command(&text(&item["command"]));
                    ("shell".to_owned(), json!({"command":command}))
                }
                "fileChange" => (
                    "edit".to_owned(),
                    json!({"path":item["changes"][0]["path"]}),
                ),
                "webSearch" => ("web_search".to_owned(), json!({"query":item["query"]})),
                "mcpToolCall" => (
                    format!("mcp__{}__{}", text(&item["server"]), text(&item["tool"])),
                    Value::Null,
                ),
                _ => ("plan".to_owned(), Value::Null),
            };
            events.push(Event::ToolStart {
                id: id.clone(),
                name,
                input,
            });
        }
        if done {
            let failed = item["exitCode"].as_i64().is_some_and(|code| code != 0)
                || matches!(
                    item["status"].as_str(),
                    Some("failed" | "declined" | "interrupted")
                );
            events.push(Event::ToolEnd {
                id,
                failed,
                output: text(&item["aggregatedOutput"]),
            });
        }
        events
    }
}
