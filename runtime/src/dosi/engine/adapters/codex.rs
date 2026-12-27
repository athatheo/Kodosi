//! Codex with `exec --json`. Each turn is a process of its own.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::{Adapter, Choice, Event, Framing, Input, Launch, owned, some_text, text};
use crate::chat::codex_command;

#[derive(Default)]
pub(super) struct Codex {
    started: HashSet<String>,
    problem: Option<String>,
}

impl Adapter for Codex {
    fn launch(&mut self, choice: &Choice<'_>, message: Option<&str>) -> Launch {
        let mut arguments = owned(&["exec"]);
        if let Some(conversation) = choice.conversation.filter(|_| choice.resume) {
            arguments.extend(owned(&["resume", conversation]));
        }
        arguments.extend(owned(&[
            "--json",
            "--skip-git-repo-check",
            "--dangerously-bypass-approvals-and-sandbox",
        ]));
        if let Some(model) = choice.model {
            arguments.extend(owned(&["-m", model]));
        }
        if let Some(effort) = choice.effort {
            arguments.extend(owned(&["--effort", effort]));
        }
        if !choice.system_prompt.is_empty() {
            let instructions = crate::agents::codex_instructions(choice.system_prompt);
            arguments.extend(owned(&["-c", &instructions]));
        }
        arguments.push("-".to_owned());
        Launch {
            arguments,
            framing: Framing::Lines,
            variables: Vec::new(),
            input: Input::Whole(message.unwrap_or_default().to_owned()),
        }
    }

    fn problem(&mut self) -> Option<String> {
        self.problem.take()
    }

    fn parse(&mut self, said: &Value) -> Vec<Event> {
        match said["type"].as_str() {
            Some("thread.started") => {
                let conversation = some_text(&said["thread_id"]);
                conversation.map(Event::Conversation).into_iter().collect()
            }
            Some("item.started") => self.item(&said["item"], false),
            Some("item.completed") => self.item(&said["item"], true),
            Some("turn.completed") => vec![Event::TurnEnd {
                failed: false,
                problem: None,
            }],
            Some("turn.failed") => vec![Event::TurnEnd {
                failed: true,
                problem: some_text(&said["error"]["message"]).or_else(|| self.problem.take()),
            }],
            Some("error") => {
                self.problem = some_text(&said["message"]);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

impl Codex {
    fn item(&mut self, item: &Value, done: bool) -> Vec<Event> {
        let id = text(&item["id"]);
        let (name, input) = match item["type"].as_str().unwrap_or_default() {
            kind @ ("agent_message" | "reasoning") if done => {
                return vec![Event::Words {
                    block: id,
                    text: text(&item["text"]),
                    thought: kind == "reasoning",
                    done,
                }];
            }
            "command_execution" => {
                let command = codex_command(&text(&item["command"]));
                ("shell".to_owned(), json!({ "command": command }))
            }
            "file_change" => ("edit".to_owned(), json!({"changes":item["changes"]})),
            "web_search" => ("web_search".to_owned(), json!({"query":item["query"]})),
            "mcp_tool_call" => (
                format!("mcp__{}__{}", text(&item["server"]), text(&item["tool"])),
                item["arguments"].clone(),
            ),
            "todo_list" => ("plan".to_owned(), Value::Null),
            "error" if done => {
                self.problem = some_text(&item["message"]);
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
        if done {
            let ended_badly = item["exit_code"].as_i64().is_some_and(|code| code != 0);
            events.push(Event::ToolEnd {
                id,
                failed: item["status"] == "failed" || ended_badly,
                output: text(&item["aggregated_output"]),
            });
        }
        events
    }
}
