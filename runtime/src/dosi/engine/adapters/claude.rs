//! Claude Code with `--output-format stream-json`.

use serde_json::{Value, json};
use uuid::Uuid;

use super::{Adapter, Choice, Event, Framing, Launch, owned, some_text, text};
use crate::dosi::conversation::clip;

#[derive(Default)]
pub(super) struct Claude {
    /// The message whose blocks stream now.
    message: String,
    open: Vec<Block>,
    unstreamed: u64,
    problem: Option<String>,
}

/// A block that streams. The whole message repeats it, without its index.
struct Block {
    message: String,
    index: u64,
    thought: bool,
}

impl Block {
    fn name(&self) -> String {
        format!("{}:{}", self.message, self.index)
    }
}

impl Adapter for Claude {
    fn launch(&mut self, choice: &Choice<'_>) -> Launch {
        let mut arguments = owned(&[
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
        ]);
        if let Some(conversation) = choice.conversation {
            let option = if choice.resume {
                "--resume"
            } else {
                "--session-id"
            };
            arguments.extend(owned(&[option, conversation]));
        }
        if let Some(model) = choice.model {
            arguments.extend(owned(&["--model", model]));
        }
        if let Some(effort) = choice.effort {
            arguments.extend(owned(&["--effort", effort]));
        }
        if !choice.system_prompt.is_empty() {
            arguments.extend(owned(&[
                "--append-system-prompt",
                choice.system_prompt,
                "--system-prompt-snapshot",
                "off",
            ]));
        }
        Launch {
            arguments,
            framing: Framing::Lines,
            variables: Vec::new(),
            first: None,
        }
    }

    fn message(&mut self, text: &str) -> Option<String> {
        Some(json!({"type":"user","message":{"role":"user","content":text}}).to_string())
    }

    fn interrupt(&mut self) -> Option<String> {
        let request = json!({"type":"control_request","request_id":Uuid::now_v7().to_string(),"request":{"subtype":"interrupt"}});
        Some(request.to_string())
    }

    fn problem(&mut self) -> Option<String> {
        self.problem.take()
    }

    fn parse(&mut self, said: &Value) -> Vec<Event> {
        match said["type"].as_str() {
            Some("system") if said["subtype"] == "init" => {
                let conversation = some_text(&said["session_id"]);
                conversation.map(Event::Conversation).into_iter().collect()
            }
            Some("stream_event") => self.stream(&said["event"]).into_iter().collect(),
            Some("assistant") if said["is_api_error_message"] == true => {
                let problem = plain(&said["message"]["content"]);
                let problem = clip(problem.trim(), 2000);
                self.problem = Some(problem).filter(|problem| !problem.is_empty());
                Vec::new()
            }
            Some("assistant") => self.assistant(&said["message"]),
            Some("user") => results(&said["message"]["content"]),
            Some("result") => {
                self.open.clear();
                let ended_well = said["subtype"].as_str().is_none_or(|end| end == "success");
                let failed = said["is_error"] == true || !ended_well;
                let problem = self.problem.take();
                vec![Event::TurnEnd {
                    failed,
                    problem: some_text(&said["result"]).or(problem).filter(|_| failed),
                }]
            }
            Some("control_request") => vec![Event::Reply(answer(said))],
            _ => Vec::new(),
        }
    }
}

impl Claude {
    fn stream(&mut self, event: &Value) -> Option<Event> {
        let index = event["index"].as_u64().unwrap_or_default();
        match event["type"].as_str()? {
            "message_start" => self.message = text(&event["message"]["id"]),
            "content_block_start" => {
                let thought = match event["content_block"]["type"].as_str()? {
                    "text" => false,
                    "thinking" => true,
                    _ => return None,
                };
                self.open.push(Block {
                    message: self.message.clone(),
                    index,
                    thought,
                });
            }
            "content_block_delta" => {
                let mut open = self.open.iter();
                let block =
                    open.find(|block| block.message == self.message && block.index == index)?;
                let delta = &event["delta"];
                let (thought, words) = match delta["type"].as_str()? {
                    "text_delta" => (false, &delta["text"]),
                    "thinking_delta" => (true, &delta["thinking"]),
                    _ => return None,
                };
                return Some(Event::Words {
                    block: block.name(),
                    text: some_text(words)?,
                    thought,
                    done: false,
                });
            }
            _ => {}
        }
        None
    }

    fn assistant(&mut self, message: &Value) -> Vec<Event> {
        let id = text(&message["id"]);
        let mut events = Vec::new();
        for content in message["content"].as_array().into_iter().flatten() {
            let kind = content["type"].as_str().unwrap_or_default();
            events.push(match kind {
                "text" | "thinking" => Event::Words {
                    block: self.whole(&id, kind == "thinking"),
                    text: text(&content[kind]),
                    thought: kind == "thinking",
                    done: true,
                },
                "tool_use" => Event::ToolStart {
                    id: text(&content["id"]),
                    name: text(&content["name"]),
                    input: content["input"].clone(),
                },
                _ => continue,
            });
        }
        events
    }

    /// The name of the block that a message repeats. A message can also come without its pieces.
    fn whole(&mut self, message: &str, thought: bool) -> String {
        let mut open = self.open.iter();
        if let Some(at) =
            open.position(|block| block.message == message && block.thought == thought)
        {
            return self.open.remove(at).name();
        }
        self.unstreamed += 1;
        format!("{message}:whole:{}", self.unstreamed)
    }
}

fn results(content: &Value) -> Vec<Event> {
    let blocks = content.as_array().into_iter().flatten();
    blocks
        .filter(|block| block["type"] == "tool_result")
        .map(|block| Event::ToolEnd {
            id: text(&block["tool_use_id"]),
            failed: block["is_error"] == true,
            output: plain(&block["content"]),
        })
        .collect()
}

fn plain(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Dosi has full control, so its agent may use every tool. It gets no other request.
fn answer(asked: &Value) -> String {
    let (id, request) = (&asked["request_id"], &asked["request"]);
    let response = if request["subtype"] == "can_use_tool" {
        let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
        json!({"subtype":"success","request_id":id,"response":{"behavior":"allow","updatedInput":input}})
    } else {
        json!({"subtype":"error","request_id":id,"error":"Kodosi does not answer this request."})
    };
    json!({"type":"control_response","response":response}).to_string()
}
