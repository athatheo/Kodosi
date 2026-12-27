//! The agents that have a chat: what each says and hears, in words of the chat.

#[cfg(unix)]
mod acp;
mod antigravity;
mod bodies;
mod calls;
mod claude;
pub(super) mod codex;
mod copilot;
mod diff;
mod form;
mod items;

use std::sync::Arc;

use antigravity::Antigravity;
use claude::Claude;
use codex::Codex;
use copilot::Copilot;
use serde_json::Value;

use super::{
    command::is_command,
    state::{Chat, Doing},
};
use crate::{
    agents::{Agent, AgentSettings, GroupedPlan, SessionFace},
    chat::facts::ChatFacts,
    text::Text,
};

#[cfg(unix)]
pub(crate) use acp::{Choices as AcpChoices, run as run_acp};
pub(crate) use claude::is_prompt as claude_prompt;
pub(crate) use codex::{message_visible as codex_message_visible, plain as codex_command};
pub(crate) use copilot::tool_succeeded as copilot_tool_succeeded;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    Message,
    Command,
    Terminal,
}

/// What the session hears of the agent in its chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatAgent {
    pub face: SessionFace,
    pub helpers: u8,
    pub runs: Option<AgentRuns>,
    pub plan: Option<Arc<GroupedPlan>>,
    /// It rests, and its chat shows a question that its program does not report.
    pub asks: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentRuns {
    pub agent: Agent,
    pub settings: AgentSettings,
}

/// The translation of an agent's words into its chat, and of what people do there into words for it.
pub(super) trait Adapter: Send {
    fn kind(&self) -> Agent;

    /// Takes what the link of the agent reports.
    fn apply(&mut self, chat: &mut Chat, event: &Value);

    /// The agent is gone, for now or for good.
    fn lost(&mut self, chat: &mut Chat);

    /// The link is heard again.
    fn back(&mut self, _chat: &mut Chat) {}

    /// Another link reports for the agent from here on.
    fn relinked(&mut self) {}

    fn does(&self) -> Doing;

    fn can_show_chat(&self) -> bool {
        true
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, Text> {
        Ok(if !literal && is_command(text) {
            Route::Command
        } else {
            Route::Message
        })
    }

    /// What goes to the agent now.
    fn commands(&mut self, chat: &mut Chat) -> Vec<Value>;

    /// Whether it says when it reads a message. If not, it can still be in the middle of a sentence about the one
    /// before.
    fn says_when_it_reads(&self) -> bool {
        true
    }

    /// Stops the turn. Gives the command for it, unless the answer to a question does it.
    fn stop(&mut self, chat: &mut Chat) -> Option<Value>;

    /// Whether only an Escape in the terminal stops what it does now.
    fn stops_by_key(&self) -> bool {
        false
    }

    /// Whether an Escape in the terminal closes what this command opened there.
    fn closes(&mut self, _chat: &mut Chat, _queued: &str) -> bool {
        false
    }

    /// Whether its terminal still shows a question that got its answer in the chat.
    fn leaves_question(&mut self, _chat: &Chat) -> bool {
        false
    }

    /// What goes to the agent for a line that changes how it works. Nothing when only its terminal
    /// takes that line.
    fn change(&mut self, _line: &str) -> Vec<Value> {
        Vec::new()
    }

    fn settings(&mut self, _chat: &mut Chat) -> Option<Value> {
        None
    }

    fn set(&mut self, _chat: &mut Chat, _key: &str, _value: &str) -> Option<Value> {
        None
    }

    fn conversation(&self) -> Option<&str> {
        None
    }

    fn works_in(&self) -> SessionFace {
        SessionFace::Terminal
    }

    /// The model, the effort, the size of the context and the permissions that it runs with, as far
    /// as it says so.
    fn runs(&self, _facts: &ChatFacts) -> AgentSettings {
        AgentSettings::default()
    }

    fn plan(&self) -> Option<Arc<GroupedPlan>> {
        None
    }
}

/// The one for this agent, if it has a chat.
pub(super) fn adapter(agent: Agent) -> Option<Box<dyn Adapter>> {
    Some(match agent {
        Agent::Claude => Box::new(Claude::default()),
        Agent::Codex => Box::new(Codex::default()),
        Agent::Copilot => Box::new(Copilot::default()),
        Agent::Antigravity => Box::new(Antigravity::default()),
        Agent::Cursor | Agent::Opencode => return None,
    })
}
