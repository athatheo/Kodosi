use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Agent, AgentAccount, AgentCatalog, AgentChoice, AgentChoiceChange, AgentInfo, AgentModel,
    AgentModels, AgentModelsReply, AgentOption, AgentPick, AgentSettings, AgentStart,
    AgentTaskKind, AgentTasksReply, AgentUpdatesReply, AgentUsageReply, Installed, ModelContext,
    Notes, Output, Permissions, as_shell_word,
    manage::AgentManager,
    quiet::{self, QuietSettings},
    shell_word, usage,
};

const FILE: &str = "launcher.json";
const CATALOG_LIFE: Duration = Duration::from_secs(30);

pub struct Launcher {
    file: PathBuf,
    home: PathBuf,
    shell: PathBuf,
    notes: PathBuf,
    state: Mutex<State>,
    writing: Mutex<()>,
    unsaved: AtomicBool,
    refreshing: AtomicBool,
    usage: usage::Readings,
    quiet: QuietSettings,
    codex_servers: OnceLock<String>,
    manager: Arc<AgentManager>,
}

pub(crate) struct Launch {
    pub(crate) line: String,
    pub(crate) chat: bool,
    pub(crate) quiet_settings: Option<PathBuf>,
    pub(crate) copilot_home: Option<PathBuf>,
    pub(crate) opens_in: Option<Agent>,
}

pub(crate) struct RunningAgent {
    pub(crate) agent: Agent,
    pub(crate) account_folder: Option<PathBuf>,
    pub(crate) settings: Option<AgentSettings>,
    pub(crate) pending: Option<AgentSettings>,
}

impl RunningAgent {
    pub(super) fn start(self, accounts: &[AgentAccount], home: &Path) -> AgentStart {
        let pending = self.pending.unwrap_or_default();
        let known = self.settings.is_some();
        let settings = self.settings.unwrap_or_default();
        let known_or_own = |value: Option<String>| known.then(|| value.unwrap_or_default());
        let model_changes = pending.model.is_some();
        let of_model = |pending: Option<String>, own: Option<String>| {
            if model_changes {
                Some(pending.unwrap_or_default())
            } else {
                pending.or_else(|| known_or_own(own))
            }
        };
        let effort = of_model(pending.effort, settings.effort);
        let context = of_model(pending.context, settings.context);
        AgentStart {
            agent: self.agent,
            account: self
                .account_folder
                .and_then(|folder| accounts.get(super::accounts::place(accounts, home, &folder)))
                .map(|account| account.name.clone()),
            model: pending.model.or_else(|| known_or_own(settings.model)),
            effort,
            context,
            permissions: pending.permissions.or(settings.permissions),
            output: pending.output.or(settings.output),
            fast: pending
                .fast
                .or_else(|| known.then(|| settings.fast.unwrap_or_default())),
            chat: None,
        }
    }
}

#[derive(Default)]
struct State {
    saved: Saved,
    catalog: Option<(Instant, AgentCatalog)>,
    installed: Installed,
    models: HashMap<Agent, AgentModels>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    #[serde(flatten)]
    choice: AgentChoice,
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
    pub fn load(data_root: &Path, home: &Path, shell: &Path) -> Self {
        let file = data_root.join(FILE);
        let saved = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            file,
            home: home.to_owned(),
            shell: shell.to_owned(),
            notes: super::notes_folder(data_root),
            state: Mutex::new(State {
                saved,
                ..State::default()
            }),
            writing: Mutex::new(()),
            unsaved: AtomicBool::new(false),
            refreshing: AtomicBool::new(false),
            usage: usage::Readings::default(),
            quiet: QuietSettings::load(data_root),
            codex_servers: OnceLock::new(),
            manager: Arc::new(AgentManager::default()),
        }
    }

    pub(crate) fn serve_codex(&self, servers: String) {
        drop(self.codex_servers.set(servers));
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn notes(&self) -> Notes {
        Notes {
            shell: self.shell.clone(),
            folder: self.notes.clone(),
            installed: self.state().installed,
            codex_servers: self.codex_servers.get().cloned(),
        }
    }

    pub async fn catalog(&self) -> Result<AgentCatalog, String> {
        let (catalog, installed) = super::catalog(&self.home, &self.shell).await?;
        Ok(self.store_catalog(catalog, installed))
    }

    pub(super) async fn refresh_catalog_from_facts(
        &self,
        facts: &super::shell::Facts,
    ) -> Result<AgentCatalog, String> {
        let (catalog, installed) = super::catalog_from_facts(&self.home, facts).await?;
        Ok(self.store_catalog(catalog, installed))
    }

    fn store_catalog(&self, catalog: AgentCatalog, installed: Installed) -> AgentCatalog {
        let mut state = self.state();
        state.catalog = Some((Instant::now(), catalog.clone()));
        state.installed = installed;
        AgentCatalog {
            choice: state.resolved(),
            ..catalog
        }
    }

    pub async fn add_account(
        &self,
        agent: Agent,
        name: &str,
    ) -> Result<AgentAccount, crate::text::Text> {
        let catalog = self.catalog().await.map_err(crate::text::Text::plain)?;
        let taken = agent_info(&catalog, agent).map_or_default(|info| {
            info.accounts
                .iter()
                .map(|account| account.name.clone())
                .collect()
        });
        let account = super::add_account(&self.home, agent, name, taken).await;
        self.state().catalog = None;
        account
    }

    pub async fn models(&self, agent: Agent, ask: bool) -> AgentModelsReply {
        // Antigravity CLI opens the browser to sign in when it runs without a sign-in, so it runs
        // for its models only when the person asks, and only a list that it gave is kept.
        let asked_first = agent == Agent::Antigravity;
        let known = asked_first
            .then(|| self.state().models.get(&agent).cloned())
            .flatten()
            .filter(|known| !known.models.is_empty());
        let models = if known.is_some() {
            known
        } else if asked_first && !ask {
            None
        } else {
            let models = super::models(&self.shell, &self.home, agent).await;
            (!asked_first || !models.models.is_empty()).then(|| {
                self.state().models.insert(agent, models.clone());
                models
            })
        };
        let listed = models.is_some();
        let models = models.unwrap_or(AgentModels {
            models: Vec::new(),
            efforts: Vec::new(),
        });
        let state = self.state();
        AgentModelsReply {
            models: models.models,
            efforts: models.efforts,
            choice: state.resolved(),
            listed,
        }
    }

    pub fn choice(&self) -> AgentChoice {
        self.state().resolved()
    }

    pub(crate) async fn usage(
        self: &Arc<Self>,
        reported: &[usage::PlanReading],
    ) -> Result<AgentUsageReply, String> {
        let catalog = self.known_catalog(false).await?;
        Ok(self
            .usage
            .refresh(&catalog, &self.shell, &self.home, reported)
            .await)
    }

    pub async fn agent_updates(self: &Arc<Self>, force: bool) -> Result<AgentUpdatesReply, String> {
        self.manager
            .check_updates(self, &self.home, &self.shell, force)
            .await
    }

    pub fn install_agent(self: &Arc<Self>, agent: Agent) -> AgentTasksReply {
        self.manager.start_task(
            self,
            self.home.clone(),
            self.shell.clone(),
            agent,
            AgentTaskKind::Install,
        )
    }

    pub fn update_agent(self: &Arc<Self>, agent: Agent) -> AgentTasksReply {
        self.manager.start_task(
            self,
            self.home.clone(),
            self.shell.clone(),
            agent,
            AgentTaskKind::Update,
        )
    }

    pub async fn agent_tasks(&self, after: Option<u64>) -> AgentTasksReply {
        self.manager.wait_tasks(after).await
    }

    pub fn choose(&self, change: &AgentChoiceChange) {
        self.state().saved.apply(change);
    }

    pub async fn save(self: Arc<Self>) {
        if self.unsaved.swap(true, Ordering::AcqRel) {
            return;
        }
        let saved = tokio::task::spawn_blocking(move || {
            let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
            self.unsaved.store(false, Ordering::Release);
            let bytes = serde_json::to_vec(&self.state().saved)?;
            kodosi_os::fs::write_private(&self.file, &bytes)
        })
        .await
        .map_err(std::io::Error::from)
        .and_then(|saved| saved);
        if let Err(error) = saved {
            tracing::warn!(%error, "the launch choice was not saved");
        }
    }

    pub(crate) async fn start_like(self: &Arc<Self>, running: RunningAgent) -> AgentStart {
        let catalog = self.known_catalog(false).await.ok();
        let accounts = catalog
            .as_ref()
            .and_then(|catalog| agent_info(catalog, running.agent))
            .map_or(&[][..], |info| info.accounts.as_slice());
        let mut start = running.start(accounts, &self.home);
        let models = self.known_models(start.agent, start.model.as_deref()).await;
        let listed = |id: &str| models.models.iter().find(|model| model.id == id);
        if start
            .model
            .as_deref()
            .is_some_and(|id| !id.is_empty() && listed(id).is_none())
        {
            start.model = None;
        }
        let model = match start.model.as_deref() {
            Some(id) => listed(id),
            None => self
                .state()
                .saved
                .choice
                .pick(start.agent)
                .model
                .as_deref()
                .and_then(listed),
        };
        if start.effort.as_deref().is_some_and(|id| {
            !id.is_empty() && !efforts(&models, model).any(|effort| effort.id == id)
        }) {
            start.effort = None;
        }
        if start
            .context
            .as_deref()
            .is_some_and(|id| !id.is_empty() && !contexts(model).any(|context| context.id == id))
        {
            start.context = None;
        }
        start
    }

    pub(crate) async fn line(
        self: &Arc<Self>,
        start: &AgentStart,
        name: &str,
    ) -> Result<Launch, String> {
        let mut catalog = self.known_catalog(false).await?;
        let fresh = |catalog: &AgentCatalog| {
            agent_info(catalog, start.agent).is_some_and(|info| {
                info.installed
                    && start.account.as_ref().is_none_or(|name| {
                        info.accounts.iter().any(|account| &account.name == name)
                    })
            })
        };
        if !fresh(&catalog) {
            catalog = self.known_catalog(true).await?;
        }
        let info = agent_info(&catalog, start.agent)
            .ok_or_else(|| format!("{} is not known.", start.agent.label()))?;
        if !info.installed {
            return Err(format!(
                "{} is not installed. Install it with: {}",
                start.agent.label(),
                info.install
            ));
        }
        let saved = self.state().saved.choice.pick(start.agent);
        let wanted = |explicit: &Option<String>, saved: &Option<String>| {
            explicit
                .as_ref()
                .map_or_else(|| saved.is_some(), |value| !value.is_empty())
        };
        let models = if wanted(&start.model, &saved.model)
            || wanted(&start.effort, &saved.effort)
            || wanted(&start.context, &saved.context)
        {
            Some(self.known_models(start.agent, start.model.as_deref()).await)
        } else {
            None
        };
        let (line, pick) = plan(info, models.as_ref(), &saved, start, name, &self.shell)?;
        let in_chat = pick.chat;
        let account = info
            .accounts
            .iter()
            .find(|account| pick.account.as_ref() == Some(&account.name))
            .and_then(|account| account.folder_in(&self.home));
        let quiet_settings = account
            .clone()
            .zip(pick.output)
            .and_then(|(folder, output)| quiet::settings_file(start.agent, output, &folder));
        let copilot_home = account.filter(|_| start.agent == Agent::Copilot);
        let opens_in = (info.chat && in_chat).then_some(start.agent);
        {
            let mut state = self.state();
            let opens_in_chat = state.saved.choice.pick(start.agent).chat;
            state.saved.apply(&AgentChoiceChange::Tab {
                agent: Some(start.agent),
            });
            state.saved.apply(&AgentChoiceChange::Pick(AgentPick {
                chat: opens_in_chat,
                ..pick
            }));
        }
        Arc::clone(self).save().await;
        Ok(Launch {
            line: start.agent.with_context(&line, &self.notes()),
            chat: in_chat && start.agent.runs_in_chat(),
            quiet_settings,
            copilot_home,
            opens_in,
        })
    }

    pub(crate) fn quiet_settings_of(&self, terminal: Uuid) -> Option<PathBuf> {
        self.quiet.held_by(terminal)
    }

    pub(crate) async fn hold_quiet(self: &Arc<Self>, terminal: Uuid, settings: PathBuf) -> bool {
        let launcher = Arc::clone(self);
        tokio::task::spawn_blocking(move || launcher.quiet.hold(terminal, &settings))
            .await
            .unwrap_or(false)
    }

    pub(crate) async fn release_quiet_hold(self: &Arc<Self>, terminal: Uuid, settings: PathBuf) {
        let launcher = Arc::clone(self);
        drop(
            tokio::task::spawn_blocking(move || launcher.quiet.release_hold(terminal, &settings))
                .await,
        );
    }

    pub(crate) fn release_quiet(self: &Arc<Self>, terminal: Uuid) {
        if self.quiet.held_by(terminal).is_some() {
            let launcher = Arc::clone(self);
            drop(tokio::task::spawn_blocking(move || {
                launcher.quiet.release(terminal);
            }));
        }
    }

    pub(crate) async fn release_all_quiet(self: &Arc<Self>) {
        let launcher = Arc::clone(self);
        drop(tokio::task::spawn_blocking(move || launcher.quiet.release_all()).await);
    }

    pub(crate) async fn account_of(self: &Arc<Self>, agent: Agent, folder: &Path) -> Option<u8> {
        let mut place = None;
        for refresh in [false, true] {
            let catalog = self.known_catalog(refresh).await.ok()?;
            let accounts = &agent_info(&catalog, agent)?.accounts;
            place = Some(super::accounts::place(accounts, &self.home, folder));
            if place.is_some_and(|place| place < accounts.len()) {
                break;
            }
        }
        place.map(|place| u8::try_from(place).unwrap_or(u8::MAX))
    }

    pub async fn cached_catalog(self: &Arc<Self>) -> Result<AgentCatalog, String> {
        let catalog = self.known_catalog(false).await?;
        Ok(AgentCatalog {
            choice: self.choice(),
            ..catalog
        })
    }

    /// A start does not wait for the person's shell to list the agents again: an older list serves
    /// it, and the new one comes in the background.
    pub(crate) async fn known_catalog(
        self: &Arc<Self>,
        refresh: bool,
    ) -> Result<AgentCatalog, String> {
        let known = if refresh {
            None
        } else {
            self.state().catalog.clone()
        };
        let Some((at, catalog)) = known else {
            return self.catalog().await;
        };
        if at.elapsed() >= CATALOG_LIFE && !self.refreshing.swap(true, Ordering::AcqRel) {
            let launcher = Arc::clone(self);
            tokio::spawn(async move {
                drop(launcher.catalog().await);
                launcher.refreshing.store(false, Ordering::Release);
            });
        }
        Ok(catalog)
    }

    async fn known_models(&self, agent: Agent, model: Option<&str>) -> AgentModels {
        if let Some(models) = self.state().models.get(&agent)
            && model.is_none_or(|id| id.is_empty() || models.models.iter().any(|m| m.id == id))
        {
            return models.clone();
        }
        let models = super::models(&self.shell, &self.home, agent).await;
        self.state().models.insert(agent, models.clone());
        models
    }
}

impl AgentChoice {
    pub(crate) fn pick(&self, agent: Agent) -> AgentPick {
        self.picks
            .iter()
            .find(|pick| pick.agent == agent)
            .cloned()
            .unwrap_or(AgentPick {
                agent,
                account: None,
                model: None,
                effort: None,
                context: None,
                permissions: None,
                output: None,
                fast: false,
                chat: false,
            })
    }

    pub(crate) fn apply(&mut self, change: &AgentChoiceChange) {
        match change {
            AgentChoiceChange::Tab { agent } => self.agent = *agent,
            AgentChoiceChange::Pick(pick) => {
                if pick.chat != self.pick(pick.agent).chat {
                    self.view_chosen = true;
                }
                self.set(pick.clone());
            }
            AgentChoiceChange::View { chat } => {
                for agent in Agent::ALL.into_iter().filter(|agent| agent.has_chat()) {
                    let mut pick = self.pick(agent);
                    pick.chat = *chat;
                    self.set(pick);
                }
                self.view_chosen = true;
            }
        }
    }

    fn set(&mut self, pick: AgentPick) {
        match self
            .picks
            .iter_mut()
            .find(|saved| saved.agent == pick.agent)
        {
            Some(saved) => *saved = pick,
            None => self.picks.push(pick),
        }
    }
}

impl State {
    fn resolved(&self) -> AgentChoice {
        AgentChoice {
            agent: self.saved.choice.agent.or_else(|| self.first_agent()),
            picks: Agent::ALL
                .into_iter()
                .map(|agent| self.resolved_pick(agent))
                .collect(),
            view_chosen: self.saved.choice.view_chosen,
        }
    }

    fn first_agent(&self) -> Option<Agent> {
        let (_, catalog) = self
            .catalog
            .as_ref()
            .filter(|_| !self.saved.plain_terminal)?;
        Agent::ALL
            .into_iter()
            .find(|agent| agent_info(catalog, *agent).is_some_and(|info| info.installed))
    }

    fn resolved_pick(&self, agent: Agent) -> AgentPick {
        let mut saved = self.saved.choice.pick(agent);
        saved.permissions = Some(permissions_of(agent, saved.permissions));
        saved.output = Some(output_of(agent, saved.output));
        saved.fast = fast_of(agent, saved.fast);
        let account = match self
            .catalog
            .as_ref()
            .and_then(|(_, catalog)| agent_info(catalog, agent))
        {
            Some(info) => saved
                .account
                .as_ref()
                .and_then(|name| info.accounts.iter().find(|account| &account.name == name))
                .or_else(|| info.accounts.first())
                .map(|account| account.name.clone()),
            None => saved.account.clone(),
        };
        let Some(models) = self.models.get(&agent) else {
            return AgentPick { account, ..saved };
        };
        let model = saved
            .model
            .as_deref()
            .and_then(|id| models.models.iter().find(|model| model.id == id));
        let effort = saved
            .effort
            .as_deref()
            .and_then(|id| efforts(models, model).find(|effort| effort.id == id));
        let context = saved
            .context
            .as_deref()
            .and_then(|id| contexts(model).find(|context| context.id == id));
        AgentPick {
            agent,
            account,
            model: model.map(|model| model.id.clone()),
            effort: effort.map(|effort| effort.id.clone()),
            context: context.map(|context| context.id.clone()),
            ..saved
        }
    }
}

fn permissions_of(agent: Agent, saved: Option<Permissions>) -> Permissions {
    saved
        .filter(|permissions| agent.permission_words(*permissions).is_some())
        .unwrap_or_else(|| agent.default_permissions())
}

fn output_of(agent: Agent, saved: Option<Output>) -> Output {
    saved
        .filter(|output| agent.output_words(*output).is_some())
        .unwrap_or_else(|| agent.default_output())
}

const fn fast_of(agent: Agent, saved: bool) -> bool {
    saved && agent.has_fast()
}

fn agent_info(catalog: &AgentCatalog, agent: Agent) -> Option<&AgentInfo> {
    catalog.agents.iter().find(|info| info.agent == agent)
}

fn efforts<'a>(
    models: &'a AgentModels,
    model: Option<&'a AgentModel>,
) -> impl Iterator<Item = &'a AgentOption> {
    models
        .efforts
        .iter()
        .filter(move |effort| model.is_none_or(|model| model.efforts.contains(&effort.id)))
}

fn contexts(model: Option<&AgentModel>) -> impl Iterator<Item = &ModelContext> {
    model.into_iter().flat_map(|model| &model.contexts)
}

fn listed<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let names = items.collect::<Vec<_>>();
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}

pub(super) fn plan(
    info: &AgentInfo,
    models: Option<&AgentModels>,
    saved: &AgentPick,
    start: &AgentStart,
    name: &str,
    shell: &Path,
) -> Result<(String, AgentPick), String> {
    let label = info.agent.label();
    let account = match start.account.as_deref() {
        Some(name) => info
            .accounts
            .iter()
            .find(|account| account.name == name)
            .ok_or_else(|| {
                format!(
                    "{label} has no account named {name}. Accounts: {}.",
                    listed(info.accounts.iter().map(|account| account.name.as_str()))
                )
            })?,
        None => saved
            .account
            .as_deref()
            .and_then(|name| info.accounts.iter().find(|account| account.name == name))
            .or_else(|| info.accounts.first())
            .ok_or_else(|| format!("{label} has no account."))?,
    };
    let empty = AgentModels {
        models: Vec::new(),
        efforts: Vec::new(),
    };
    let models = models.unwrap_or(&empty);
    let model = match start.model.as_deref() {
        Some("") => None,
        Some(id) => Some(
            models
                .models
                .iter()
                .find(|model| model.id == id)
                .ok_or_else(|| {
                    format!(
                        "{label} has no model {id}. Models: {}.",
                        listed(models.models.iter().map(|model| model.id.as_str()))
                    )
                })?,
        ),
        None => saved
            .model
            .as_deref()
            .and_then(|id| models.models.iter().find(|model| model.id == id)),
    };
    let effort = match start.effort.as_deref() {
        Some("") => None,
        Some(id) => Some(
            efforts(models, model)
                .find(|effort| effort.id == id)
                .ok_or_else(|| {
                    format!(
                        "{label} has no effort {id} here. Efforts: {}.",
                        listed(efforts(models, model).map(|effort| effort.id.as_str()))
                    )
                })?,
        ),
        None => saved
            .effort
            .as_deref()
            .and_then(|id| efforts(models, model).find(|effort| effort.id == id)),
    };
    let context = match start.context.as_deref() {
        Some("") => None,
        Some(id) => Some(
            contexts(model)
                .find(|context| context.id == id)
                .ok_or_else(|| {
                    format!(
                        "{label} has no context window {id} here. Context windows: {}.",
                        listed(contexts(model).map(|context| context.id.as_str()))
                    )
                })?,
        ),
        None => saved
            .context
            .as_deref()
            .and_then(|id| contexts(model).find(|context| context.id == id)),
    };
    let chose = modes(info.agent, saved, start)?;
    let in_chat = start.chat.unwrap_or(saved.chat);
    let chosen = [
        model.map(|model| model.argument.clone()),
        effort.map(|effort| effort.argument.clone()),
        context
            .zip(info.agent.context_flag())
            .and_then(|(context, flag)| Some(format!("{flag} {}", shell_word(&context.id)?))),
        info.agent
            .name_flag()
            .zip(info.agent.conversation_name(name))
            .filter(|_| !crate::names::is_generated(name))
            .map(|(flag, name)| format!("{flag} {}", as_shell_word(shell, name))),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    Ok((
        start_line(
            info.agent,
            &account.command,
            chosen,
            &chose,
            in_chat && info.agent.runs_in_chat(),
            shell,
        ),
        AgentPick {
            agent: info.agent,
            account: Some(account.name.clone()),
            model: model.map(|model| model.id.clone()),
            effort: effort.map(|effort| effort.id.clone()),
            context: context.map(|context| context.id.clone()),
            permissions: Some(chose.permissions),
            output: Some(chose.output),
            fast: false,
            chat: in_chat,
        },
    ))
}

fn start_line(
    agent: Agent,
    command: &str,
    chosen: Vec<String>,
    chose: &Modes,
    chat: bool,
    shell: &Path,
) -> String {
    let quoted = |words: &[&str]| {
        words
            .iter()
            .map(|word| as_shell_word(shell, word))
            .collect::<Vec<_>>()
    };
    let words = if chat {
        let (session, server): (&[&str], &[&str]) = match chose.permissions {
            Permissions::Ask => (&["--mode="], &[]),
            Permissions::Auto => (&["--mode", "auto"], &[]),
            Permissions::Unrestricted => (&[], chose.permission_words),
        };
        std::iter::once("kodosi acp".to_owned())
            .chain(chosen)
            .chain(quoted(session))
            .chain(["--".to_owned(), command.to_owned(), "acp".to_owned()])
            .chain(quoted(server))
            .collect::<Vec<_>>()
    } else {
        let mut modes = chose
            .permission_words
            .iter()
            .chain(chose.output_words)
            .chain(chose.fast_words)
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>();
        let modes = if agent == Agent::Antigravity {
            modes.extend(["--settings".to_owned(), super::ANTIGRAVITY_TITLE.to_owned()]);
            super::one_settings(modes)
        } else {
            modes
        };
        std::iter::once(command.to_owned())
            .chain(chosen)
            .chain(modes.iter().map(|word| as_shell_word(shell, word)))
            .collect::<Vec<_>>()
    };
    words.join(" ")
}

struct Modes {
    permissions: Permissions,
    output: Output,
    permission_words: &'static [&'static str],
    output_words: &'static [&'static str],
    fast_words: &'static [&'static str],
}

fn modes(agent: Agent, saved: &AgentPick, start: &AgentStart) -> Result<Modes, String> {
    let label = agent.label();
    let permissions = start
        .permissions
        .unwrap_or_else(|| permissions_of(agent, saved.permissions));
    let permission_words = agent.permission_words(permissions).ok_or_else(|| {
        format!(
            "{label} has no permissions {}. Permissions: {}.",
            permissions.name(),
            listed(agent.permissions().into_iter().map(Permissions::name))
        )
    })?;
    let output = start
        .output
        .unwrap_or_else(|| output_of(agent, saved.output));
    let output_words = agent.output_words(output).ok_or_else(|| {
        format!(
            "{label} has no output {}. Outputs: {}.",
            output.name(),
            listed(agent.outputs().into_iter().map(Output::name))
        )
    })?;
    let fast = start.fast.unwrap_or_else(|| fast_of(agent, saved.fast));
    let fast_words = match agent.fast_words(fast) {
        Some(words) => words,
        None if fast => return Err(format!("{label} has no fast mode.")),
        None => &[],
    };
    Ok(Modes {
        permissions,
        output,
        permission_words,
        output_words,
        fast_words,
    })
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
