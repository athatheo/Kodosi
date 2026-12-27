//! The line that starts an agent as the person chose it, or like one that runs.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Map, Value};

use super::{
    Launcher, Notes,
    accounts::{self, AgentHere},
    as_shell_word, quote,
};
use crate::agents::{
    Agent, AgentAccount, AgentModels, AgentPick, AgentStart, Permissions, live::AgentSettings,
};

/// A line for the shell of a session, and what goes with it.
#[derive(Default)]
pub(crate) struct Launch {
    pub(crate) line: String,
    /// The agent whose chat the session shows first.
    pub(crate) opens_in: Option<Agent>,
    /// The agent of the line, and the folder of its account.
    pub(super) agent: Option<(Agent, Option<PathBuf>)>,
}

pub(crate) struct RunningAgent {
    pub(crate) agent: Agent,
    pub(crate) account_folder: Option<PathBuf>,
    pub(crate) settings: Option<AgentSettings>,
    pub(crate) pending: Option<AgentSettings>,
}

impl RunningAgent {
    /// An empty name says that it runs without one.
    fn start(self, accounts: &[AgentAccount], home: &Path) -> AgentStart {
        let known = self.settings.is_some();
        let pending = self.pending.unwrap_or_default();
        let now = self.settings.unwrap_or_default().changed(&pending);
        let all_known = known || pending.model.is_some();
        let said = |value: Option<String>| value.or_else(|| all_known.then(String::new));
        let account = self
            .account_folder
            .and_then(|folder| accounts.get(accounts::place(accounts, home, &folder)));
        AgentStart {
            agent: self.agent,
            account: account.map(|account| account.name.clone()),
            model: said(now.model),
            effort: said(now.effort),
            context: said(now.context),
            permissions: now.permissions,
            output: now.output,
            fast: now.fast.or(known.then_some(false)),
            chat: None,
        }
    }
}

impl AgentStart {
    fn named(&self) -> [Option<&str>; 3] {
        [&self.model, &self.effort, &self.context].map(Option::as_deref)
    }
}

impl Launcher {
    pub(crate) async fn start_like(self: &Arc<Self>, running: RunningAgent) -> AgentStart {
        let catalog = self.known_catalog(false).await;
        let here = catalog.get(running.agent);
        let start = running.start(here.map_or(&[], |here| &here.accounts), &self.home);
        let models = self.known_models(start.agent, start.model.as_deref()).await;
        let saved = self.chosen().choice.pick(start.agent);
        // What the agent has no more gives way to the last choice.
        let (settled, _) = settle(&models, &saved, start.named());
        let [model, effort, context] = settled.map(|name| Some(name.unwrap_or_default()));
        AgentStart {
            model,
            effort,
            context,
            ..start
        }
    }

    /// A line that is whole already, with a prompt behind it.
    pub(crate) fn own_line(&self, line: &str, prompt: Option<&str>) -> Launch {
        let prompt = prompt.map(|prompt| quote(&self.shell, prompt.trim()));
        Launch {
            line: [Some(line), prompt.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" "),
            ..Launch::default()
        }
    }

    pub(crate) async fn line(
        self: &Arc<Self>,
        start: &AgentStart,
        name: &str,
        prompt: Option<&str>,
    ) -> Result<Launch, String> {
        let agent = start.agent;
        let can_start = |here: &&AgentHere| {
            let account = start.account.as_deref();
            account.is_none_or(|name| here.account_named(name).is_ok())
        };
        let mut catalog = self.known_catalog(false).await;
        if catalog.get(agent).filter(can_start).is_none() {
            catalog = self.known_catalog(true).await;
        }
        let here = catalog.get(agent).ok_or_else(|| {
            format!(
                "{} is not installed. Install it with: {}",
                agent.label(),
                agent.known().install
            )
        })?;

        let before = self.chosen();
        let saved = before.choice.pick(agent);
        let last = [&saved.model, &saved.effort, &saved.context].map(Option::as_deref);
        let mut wanted = start.named().into_iter().zip(last);
        let models = if wanted.any(|(named, last)| named.or(last).is_some_and(|id| !id.is_empty()))
        {
            self.known_models(agent, start.model.as_deref()).await
        } else {
            Arc::default()
        };
        let (account, pick) = picked(here, &models, &saved, start)?;
        let in_chat = start.chat.unwrap_or(saved.chat);
        let served = in_chat && agent.runs_in_chat();
        let notes = self.notes();
        let line = start_line(&pick, &account.command, name, served, prompt, &notes);
        let folder = account.folder_in(&self.home);
        self.keep(
            &before,
            AgentPick {
                fast: false,
                ..pick
            },
        );
        self.saved().await;
        Ok(Launch {
            line,
            opens_in: (agent.has_chat() && in_chat).then_some(agent),
            agent: Some((agent, folder)),
        })
    }
}

/// The model, the effort and the context window that a start names, and else those that the person
/// chose last, while the agent has them. Beside them the first name that the agent does not have.
pub(super) fn settle(
    models: &AgentModels,
    saved: &AgentPick,
    [model, effort, context]: [Option<&str>; 3],
) -> ([Option<String>; 3], Option<String>) {
    let mut missing = None;
    let mut choose = |named: Option<&str>, last: &Option<String>, has: &[&str], what, here, all| {
        let is_there = |id: &&str| has.contains(id);
        let named = named.filter(|id| {
            let good = id.is_empty() || is_there(id);
            if !good && missing.is_none() {
                missing = Some(lacks(saved.agent, &format!("{what} {id}{here}"), all, has));
            }
            good
        });
        let chosen = named.or(last.as_deref()).filter(is_there);
        chosen.map(str::to_owned)
    };

    let has: Vec<_> = models.models.iter().map(|own| own.id.as_str()).collect();
    let model = choose(model, &saved.model, &has, "model", "", "Models");
    let own = models
        .models
        .iter()
        .find(|own| Some(&own.id) == model.as_ref());

    let efforts = own.map_or(&models.efforts, |model| &model.efforts);
    let has: Vec<_> = efforts.iter().map(String::as_str).collect();
    let effort = choose(effort, &saved.effort, &has, "effort", " here", "Efforts");

    let contexts = own.into_iter().flat_map(|model| &model.contexts);
    let has: Vec<_> = contexts.map(|own| own.id.as_str()).collect();
    let (what, all) = ("context window", "Context windows");
    let context = choose(context, &saved.context, &has, what, " here", all);
    ([model, effort, context], missing)
}

/// What a start picks, each part of which the agent has to have.
fn picked<'a>(
    here: &'a AgentHere,
    models: &AgentModels,
    saved: &AgentPick,
    start: &AgentStart,
) -> Result<(&'a AgentAccount, AgentPick), String> {
    let (agent, known) = (here.agent, here.agent.known());
    let account = match &start.account {
        Some(name) => here.account_named(name)?,
        None => here
            .usual_account(saved)
            .ok_or_else(|| format!("{} has no account.", agent.label()))?,
    };
    let ([model, effort, context], missing) = settle(models, saved, start.named());
    if let Some(missing) = missing {
        return Err(missing);
    }
    let permissions = start
        .permissions
        .unwrap_or_else(|| known.permissions_of(saved));
    if known.permissions.start(permissions).is_none() {
        let what = format!("permissions {}", permissions.name());
        let has: Vec<_> = known
            .permissions
            .choices()
            .iter()
            .map(|own| own.name())
            .collect();
        return Err(lacks(agent, &what, "Permissions", &has));
    }
    let output = start.output.unwrap_or_else(|| known.output_of(saved));
    if known.output.start(output).is_none() {
        let what = format!("output {}", output.name());
        let has: Vec<_> = known.outputs().iter().map(|own| own.name()).collect();
        return Err(lacks(agent, &what, "Outputs", &has));
    }
    let fast = start.fast.unwrap_or_else(|| known.fast_of(saved));
    if fast && known.fast.start(true).is_none() {
        return Err(format!("{} has no fast mode.", agent.label()));
    }
    let pick = AgentPick {
        agent,
        account: Some(account.name.clone()),
        model,
        effort,
        context,
        permissions: Some(permissions),
        output: Some(output),
        fast,
        chat: saved.chat,
    };
    Ok((account, pick))
}

pub(super) fn lacks(agent: Agent, what: &str, all: &str, has: &[&str]) -> String {
    let has = if has.is_empty() {
        "none".to_owned()
    } else {
        has.join(", ")
    };
    format!("{} has no {what}. {all}: {has}.", agent.label())
}

/// The line for the person's shell. A `served` agent answers the chat in place of its terminal.
fn start_line(
    pick: &AgentPick,
    command: &str,
    name: &str,
    served: bool,
    prompt: Option<&str>,
    notes: &Notes,
) -> String {
    let (agent, known, shell) = (pick.agent, pick.agent.known(), &notes.shell);
    let prompt = prompt.map(|prompt| quote(shell, prompt.trim()));
    let quoted = |words: &[&str]| -> Vec<_> {
        let words = words.iter().map(|word| as_shell_word(shell, word));
        words.collect()
    };
    let mut chosen = agent.model_words(&AgentSettings {
        model: pick.model.clone(),
        effort: pick.effort.clone(),
        context: pick.context.clone(),
        ..AgentSettings::default()
    });
    if let Some((flag, _)) = known.name_flag
        && let Some(name) = agent.conversation_name(name)
        && !crate::names::is_generated(name)
    {
        chosen.push(format!("{flag} {}", as_shell_word(shell, name)));
    }
    let mode = pick
        .permissions
        .and_then(|mode| known.permissions.start(mode));
    let mode = mode.unwrap_or_default();
    if served {
        let prompt = prompt.map(|prompt| format!("--prompt {prompt}"));
        let session = server_mode(pick.permissions);
        let server = if session.is_empty() { mode } else { &[] };
        let server_line = ["--".to_owned(), command.to_owned(), "acp".to_owned()];
        let words = [
            vec!["kodosi acp".to_owned()],
            Vec::from_iter(prompt),
            chosen,
            quoted(session),
            server_line.to_vec(),
            quoted(server),
        ];
        return words.concat().join(" ");
    }
    let output = pick.output.and_then(|output| known.output.start(output));
    let fast = known.fast.start(pick.fast);
    let modes = [
        mode,
        output.unwrap_or_default(),
        fast.unwrap_or_default(),
        known.always,
    ];
    let command = vec![command.to_owned()];
    let words = match one_settings(&modes) {
        Some((others, settings)) => {
            let settings = quoted(&["--settings", &settings]);
            [command, chosen, quoted(&others), settings].concat()
        }
        None => [command, chosen, quoted(&modes.concat())].concat(),
    };
    let line = agent.with_context(&words.join(" "), notes);
    let flag = known.prompt_flag.filter(|_| prompt.is_some());
    let words = [Some(line.as_str()), flag, prompt.as_deref()];
    words.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// How Kodosi's server starts a conversation with these permissions. Others are for the agent itself.
pub(super) fn server_mode(permissions: Option<Permissions>) -> &'static [&'static str] {
    match permissions {
        Some(Permissions::Ask) => &["--mode="],
        Some(Permissions::Auto) => &["--mode", "auto"],
        Some(Permissions::Unrestricted) | None => &[],
    }
}

/// Antigravity CLI takes only its last `--settings`, so several become one after the other words.
fn one_settings(modes: &[&[&'static str]]) -> Option<(Vec<&'static str>, String)> {
    let (settings, others): (Vec<_>, Vec<_>) = modes
        .iter()
        .partition(|words| words.first() == Some(&"--settings"));
    let read = |words: &&[&str]| serde_json::from_str::<Map<String, Value>>(words.get(1)?).ok();
    let all: Map<_, _> = settings.iter().filter_map(read).flatten().collect();
    (settings.len() > 1).then(|| (others.concat(), Value::Object(all).to_string()))
}
