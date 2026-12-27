//! How Dosi starts each agent, and what it understands of what the agent says.

use std::path::Path;

use serde_json::Value;

use super::process::Framing;
use crate::agents::Agent;

mod claude;
mod codex;
mod copilot;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::dosi) enum Event {
    /// The agent's own name of its conversation.
    Conversation(String),
    /// It does not have the conversation that it should continue.
    ConversationLost,
    /// The next words of a text or a thought or, when it is done, all of them. Then they can be
    /// missing if they came before.
    Words {
        block: String,
        text: String,
        thought: bool,
        done: bool,
    },
    /// The provider withdrew public text it began to stream.
    Retract { block: String },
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
    /// A line that it gets at once.
    Reply(String),
    TurnEnd {
        failed: bool,
        problem: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::dosi) struct Launch {
    pub arguments: Vec<String>,
    pub framing: Framing,
    pub variables: Vec<(String, String)>,
    /// An opening request, before the first turn can start.
    pub first: Option<String>,
}

pub(in crate::dosi) struct Choice<'a> {
    pub conversation: Option<&'a str>,
    pub resume: bool,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub system_prompt: &'a str,
    pub directory: &'a Path,
}

pub(in crate::dosi) trait Adapter: Send + Sync {
    fn launch(&mut self, choice: &Choice<'_>) -> Launch;

    fn parse(&mut self, said: &Value) -> Vec<Event>;

    /// The request that starts a turn, once the agent is ready.
    fn message(&mut self, text: &str) -> Option<String>;

    /// The line that stops the turn, if the agent knows one.
    fn interrupt(&mut self) -> Option<String> {
        None
    }

    /// What went wrong, if the agent ended before it said that the turn was over.
    fn problem(&mut self) -> Option<String> {
        None
    }

    /// Whether it has yet to say that it is ready.
    fn sets_up(&self) -> bool {
        false
    }

    /// Waiting for a receipt after the prompt was sent. It may already be running.
    fn awaiting_receipt(&self) -> bool {
        false
    }
}

pub(in crate::dosi) fn adapter(agent: Agent) -> Option<Box<dyn Adapter>> {
    match agent {
        Agent::Claude => Some(Box::new(claude::Claude::default())),
        Agent::Codex => Some(Box::new(codex::Codex::default())),
        Agent::Copilot => Some(Box::new(copilot::Copilot::default())),
        _ => None,
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn some_text(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn owned(arguments: &[&str]) -> Vec<String> {
    arguments.iter().copied().map(str::to_owned).collect()
}
