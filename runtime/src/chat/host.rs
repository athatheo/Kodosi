//! The chat of an agent that runs in a session here, translated from the agent's own words.

mod agents;
mod asks;
mod command;
mod cut;
mod http;
mod json;
mod link;
mod mcp;
mod mention;
mod pictures;
mod places;
mod private;
mod queue;
pub(crate) mod relay;
mod room;
mod senders;
mod state;
#[cfg(test)]
mod tests;
mod tool;

#[cfg(unix)]
pub(crate) use agents::{AcpChoices, run_acp};
pub(crate) use agents::{
    AgentRuns, ChatAgent, claude_prompt, codex_command, codex_message_visible,
    copilot_tool_succeeded,
};
pub(crate) use link::{Links, SessionChat, report_shown};
pub(crate) use mention::{Peer, in_words};
pub(crate) use room::{ChatHandle, Key, Press};

pub(crate) const LINK_VARIABLE: &str = "KODOSI_AGENT_LINK";
pub(crate) const PIPE_VARIABLE: &str = "KODOSI_AGENT_PIPE";

const MOST_QUEUED: usize = 16;
const MOST_CALLS: usize = 4096;
const MOST_QUESTIONS: usize = 8;
const MOST_OPTIONS: usize = 16;
const MOST_TEXT: usize = 48 * 1024;
const MOST_OUTPUT: usize = 4 * 1024;
pub(super) const MOST_TARGET: usize = 400;
const MOST_COMMANDS: usize = 256;
const MOST_CHOICES: usize = 64;
