//! The agents that a person installs on a computer. `known` says what each of them can do, the
//! `Launcher` asks them and starts them, and `running` reads and changes those that run.

mod accounts;
pub(crate) mod decisions;
mod kept;
mod known;
mod launch;
mod look;
mod manage;
mod models;
mod mount;
mod plugins;
mod quote;
mod resume;
mod runner;
mod running;
pub(crate) mod server;
mod shell;
mod start;
#[cfg(test)]
mod tests;
mod usage;

pub(crate) use accounts::{AgentCatalog, account_command};
pub(crate) use known::{
    GroupedPlan, OwnTitle, antigravity_plan, antigravity_status, antigravity_title_command,
    claude_limits, codex_instructions, codex_limits, copilot_limits,
};
pub use launch::Launcher;
pub(crate) use resume::{AgentLine, Front, only_shows};
pub(crate) use runner::{Runner, runner};
pub(crate) use running::{NO_RUNNING_AGENT, asks};
pub(crate) use shell::{executable, path_with_installed_agents, tool_path};
pub(crate) use start::{Launch, RunningAgent};
pub(crate) use usage::PlanReading;
pub(crate) use {plugins::*, quote::*};
