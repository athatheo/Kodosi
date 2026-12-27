//! The agents of this computer: what is installed, what each of them has, and what the person
//! chose last.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::{
    Installed, Notes,
    accounts::{self, AgentCatalog},
    kept::{Kept, KeptBy, News, lock},
    manage::{Current, Program, major_of},
    models, shell,
    start::settle,
};
use crate::{
    agents::{
        Agent, AgentAccount, AgentChoice, AgentChoiceChange, AgentModels, AgentPick, AgentTask,
        AgentUpdate, PlanUsage,
    },
    saver::Saver,
    text::Text,
};

const FILE: &str = "launcher.json";
const CATALOG_LIFE: Duration = Duration::from_secs(30);

/// Asks the agents and the shell, and keeps what they said.
pub struct Launcher {
    pub(super) home: PathBuf,
    /// Whether this home belongs to this host, so that it may put something into it.
    pub(super) manages_home: bool,
    pub(super) shell: PathBuf,
    pub(super) notes: PathBuf,
    saved: Mutex<Saved>,
    saver: Saver,
    /// Counts what is new in the fields below that the apps see.
    pub(super) news: News,
    pub(super) catalog: Kept<(AgentCatalog, Installed)>,
    pub(super) models: KeptBy<Agent, Arc<AgentModels>>,
    pub(super) plans: KeptBy<(Agent, AgentAccount), Option<PlanUsage>>,
    pub(super) updates: Kept<HashMap<Agent, AgentUpdate>>,
    /// The installs and updates that run, and those that failed.
    pub(super) tasks: Mutex<HashMap<Agent, AgentTask>>,
    /// What each program printed for an argument.
    pub(super) answers: KeptBy<(Agent, &'static str), (Program, Option<String>)>,
    /// The version that comes after the installed one.
    pub(super) newest: KeptBy<Agent, (Current, Option<String>)>,
    codex_servers: OnceLock<String>,
    /// Whether Codex has answered once, by its program and its account.
    pub(super) codex_answered: KeptBy<(Program, Vec<(String, String)>), bool>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Saved {
    #[serde(flatten)]
    pub choice: AgentChoice,
    plain_terminal: bool,
}

impl Saved {
    fn apply(&mut self, change: &AgentChoiceChange) {
        if let AgentChoiceChange::Tab { agent } = change {
            self.plain_terminal = agent.is_none();
        }
        self.choice.apply(change);
    }
}

impl Launcher {
    pub fn load(data_root: &Path, home: &Path, shell: &Path, manages_home: bool) -> Self {
        let (saved, saver) = Saver::load(data_root.join(FILE), "the launch choice");
        let news = News::default();
        Self {
            home: home.to_owned(),
            manages_home,
            shell: shell.to_owned(),
            notes: super::notes_folder(data_root),
            saved: Mutex::new(saved),
            saver,
            catalog: Kept::telling(news.clone()),
            models: KeptBy::telling(news.clone()),
            plans: KeptBy::telling(news.clone()),
            updates: Kept::telling(news.clone()),
            tasks: Mutex::default(),
            news,
            answers: KeptBy::default(),
            newest: KeptBy::default(),
            codex_servers: OnceLock::new(),
            codex_answered: KeptBy::default(),
        }
    }

    pub(crate) fn serve_codex(&self, servers: String) {
        drop(self.codex_servers.set(servers));
    }

    pub(crate) fn notes(&self) -> Notes {
        Notes {
            shell: self.shell.clone(),
            folder: self.notes.clone(),
            installed: self.catalog.last().map_or_default(|(_, (_, has))| has),
            codex_servers: self.codex_servers.get().cloned(),
        }
    }

    /// Hears when something that the apps see is new.
    pub(crate) fn listen(&self) -> watch::Receiver<u64> {
        self.news.listen()
    }

    /// What is installed now.
    pub(crate) async fn catalog(&self) -> AgentCatalog {
        let asked = Instant::now();
        let reading = self.catalog.get(|at, _| at >= asked, self.discover());
        reading.await.0
    }

    /// What was found last. It waits for nothing.
    pub(crate) fn last_catalog(&self) -> Option<AgentCatalog> {
        self.catalog.last().map(|(_, (catalog, _))| catalog)
    }

    /// What was installed lately. An older answer is good for now, and a newer one follows beside.
    pub(crate) async fn known_catalog(self: &Arc<Self>, refresh: bool) -> AgentCatalog {
        let Some((at, (catalog, _))) = self.catalog.last().filter(|_| !refresh) else {
            return self.catalog().await;
        };
        if at.elapsed() >= CATALOG_LIFE {
            let launcher = Arc::clone(self);
            tokio::spawn(async move {
                let fresh = |at: Instant, _: &_| at.elapsed() < CATALOG_LIFE;
                launcher.catalog.get(fresh, launcher.discover()).await;
            });
        }
        catalog
    }

    pub(super) async fn discover(&self) -> (AgentCatalog, Installed) {
        let facts = shell::facts(&self.shell, true).await;
        let (home, found) = (self.home.clone(), facts.clone());
        let (catalog, cursor, opencode) = tokio::join!(
            tokio::task::spawn_blocking(move || accounts::catalog(&home, &found)),
            self.answer(&facts, Agent::Cursor, "--help"),
            self.installed_version(&facts, Agent::Opencode),
        );
        let catalog = catalog.unwrap_or_else(|error| {
            tracing::error!(%error, "the agents of this computer were not read");
            self.catalog.last().map_or_default(|(_, (last, _))| last)
        });
        let installed = Installed {
            cursor_plugins: cursor.is_some_and(|help| help.contains("--plugin-dir")),
            opencode_version: major_of(opencode.as_deref()),
        };
        (catalog, installed)
    }

    /// Makes another account of an agent. The agent starts with it next.
    pub(crate) async fn add_account(&self, agent: Agent, name: &str) -> Result<(), Text> {
        let catalog = self.catalog().await;
        let accounts = catalog.get(agent).map_or(&[][..], |here| &here.accounts);
        let taken: Vec<_> = accounts.iter().map(|own| own.name.clone()).collect();
        let (home, name) = (self.home.clone(), name.to_owned());
        let adding =
            tokio::task::spawn_blocking(move || accounts::add(&home, agent, &name, &taken));
        let added = adding
            .await
            .map_err(|error| Text::plain(error.to_string()))??;
        self.catalog().await;
        self.change(|saved| {
            let pick = AgentPick {
                account: Some(added.name),
                ..saved.choice.pick(agent)
            };
            saved.apply(&AgentChoiceChange::Pick(pick));
        });
        Ok(())
    }

    /// The program of an agent, as the person's shell finds it.
    pub(crate) async fn program(&self, agent: Agent) -> Option<PathBuf> {
        shell::executable(&self.shell, agent.program()).await
    }

    /// The folder of the account that an agent has in the person's shell.
    pub(crate) async fn shell_account(&self, agent: Agent) -> Option<PathBuf> {
        let (_, variable) = agent.known().home?;
        let facts = shell::facts(&self.shell, false).await;
        agent.account_folder(&self.home, facts.variable(variable).map(str::to_owned))
    }

    /// The place of the account with this folder in the list of the agent's accounts.
    pub(crate) async fn account_of(self: &Arc<Self>, agent: Agent, folder: &Path) -> Option<u8> {
        let mut place = None;
        for refresh in [false, true] {
            let catalog = self.known_catalog(refresh).await;
            let accounts = &catalog.get(agent)?.accounts;
            let found = accounts::place(accounts, &self.home, folder);
            place = Some(u8::try_from(found).unwrap_or(u8::MAX));
            if found < accounts.len() {
                break;
            }
        }
        place
    }

    /// The models that the agent named last, read again when `named` is not among them.
    pub(super) async fn known_models(&self, agent: Agent, named: Option<&str>) -> Arc<AgentModels> {
        let asked = Instant::now();
        let is_listed = |known: &AgentModels| {
            named.is_none_or(|id| id.is_empty() || known.models.iter().any(|own| own.id == id))
        };
        self.read_models(agent, |at, known| at >= asked || is_listed(known))
            .await
    }

    pub(super) async fn read_models(
        &self,
        agent: Agent,
        good: impl FnOnce(Instant, &AgentModels) -> bool,
    ) -> Arc<AgentModels> {
        let reading = async {
            let facts = shell::facts(&self.shell, false).await;
            Arc::new(models::models(&facts, &self.home, agent).await)
        };
        self.models
            .of(agent)
            .get(|at, models| good(at, models), reading)
            .await
    }

    /// Without a sign-in Antigravity CLI names no models, and that says nothing about them.
    pub(super) fn said_models(&self, agent: Agent) -> Option<Arc<AgentModels>> {
        let (_, said) = self.models.last(&agent)?;
        (agent != Agent::Antigravity || !said.models.is_empty()).then_some(said)
    }

    /// Whether the agent said that this model has this context window.
    pub(crate) fn has_window(&self, agent: Agent, model: &str, window: &str) -> bool {
        self.said_models(agent).is_some_and(|said| {
            let mut own = said.models.iter().filter(|own| own.id == model);
            own.any(|own| own.contexts.iter().any(|own| own.id == window))
        })
    }

    pub(crate) fn choose(&self, change: &AgentChoiceChange) {
        self.change(|saved| saved.apply(change));
    }

    fn change(&self, change: impl FnOnce(&mut Saved)) {
        let mut saved = lock(&self.saved);
        change(&mut saved);
        self.saver.save_json(&*saved);
        drop(saved);
        self.choices_changed();
    }

    /// Both the launcher and Dosi report choices through the same list of agents.
    pub(crate) fn choices_changed(&self) {
        self.news.tell();
    }

    pub(super) fn chosen(&self) -> Saved {
        lock(&self.saved).clone()
    }

    /// Keeps what a start picked. What the person chose since `before` stays.
    pub(super) fn keep(&self, before: &Saved, pick: AgentPick) {
        let agent = pick.agent;
        let tab = |saved: &Saved| (saved.choice.agent, saved.plain_terminal);
        self.change(|saved| {
            if tab(saved) == tab(before) {
                saved.apply(&AgentChoiceChange::Tab { agent: Some(agent) });
            }
            if saved.choice.pick(agent) == before.choice.pick(agent) {
                saved.apply(&AgentChoiceChange::Pick(pick));
            }
        });
    }

    pub(crate) async fn saved(&self) {
        self.saver.saved().await;
    }

    /// The pick without what its agent does not have, as far as its models are known.
    pub(crate) fn settled(&self, mut pick: AgentPick) -> AgentPick {
        if let Some(models) = self.said_models(pick.agent) {
            ([pick.model, pick.effort, pick.context], _) = settle(&models, &pick, [None; 3]);
        }
        pick
    }

    /// What the person chose last, as far as the agents still have it.
    pub(crate) fn choice(&self) -> AgentChoice {
        let saved = self.chosen();
        let catalog = self.last_catalog().unwrap_or_default();
        let picks = Agent::ALL.into_iter().map(|agent| {
            let known = agent.known();
            let mut pick = self.settled(saved.choice.pick(agent));
            pick.permissions = Some(known.permissions_of(&pick));
            pick.output = Some(known.output_of(&pick));
            pick.fast = known.fast_of(&pick);
            if let Some(here) = catalog.get(agent) {
                let account = here.usual_account(&pick);
                pick.account = account.map(|account| account.name.clone());
            }
            pick
        });
        let first = catalog.agents().next().map(|here| here.agent);
        AgentChoice {
            picks: picks.collect(),
            agent: saved
                .choice
                .agent
                .or(first.filter(|_| !saved.plain_terminal)),
        }
    }
}

impl AgentChoice {
    pub(crate) fn pick(&self, agent: Agent) -> AgentPick {
        let saved = self.picks.iter().find(|pick| pick.agent == agent);
        saved.cloned().unwrap_or(AgentPick {
            agent,
            account: None,
            model: None,
            effort: None,
            context: None,
            permissions: None,
            output: None,
            fast: false,
            chat: agent.has_chat(),
        })
    }

    pub(crate) fn apply(&mut self, change: &AgentChoiceChange) {
        match change {
            AgentChoiceChange::Tab { agent } => self.agent = *agent,
            AgentChoiceChange::Pick(pick) => self.set(pick.clone()),
            AgentChoiceChange::View { chat } => {
                for agent in Agent::ALL.into_iter().filter(|agent| agent.has_chat()) {
                    let mut pick = self.pick(agent);
                    pick.chat = *chat;
                    self.set(pick);
                }
            }
        }
    }

    fn set(&mut self, pick: AgentPick) {
        let saved = self.picks.iter_mut().find(|own| own.agent == pick.agent);
        match saved {
            Some(saved) => *saved = pick,
            None => self.picks.push(pick),
        }
    }
}
