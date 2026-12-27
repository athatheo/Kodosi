//! What the apps see of the agents here, and what is read while they look.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::future::join_all;
use tokio::time::timeout;

use super::{Launcher, PlanReading, accounts::AgentHere, kept::lock, usage::PLAN_LIFE};
use crate::agents::{
    AccountInfo, Agent, AgentChoice, AgentInfo, AgentTaskKind, AgentUpdate, AgentsLook, AgentsShown,
};

const AGENTS_LIFE: Duration = Duration::from_secs(8);
const MODELS_LIFE: Duration = Duration::from_mins(10);
/// How long a question waits for something new.
const HOLD: Duration = Duration::from_secs(12);

impl Launcher {
    /// Reads what the look wants and nobody knows. A new look, one without `after`, also gets what
    /// is old read again. The answer comes at once when there is something else than the asker has
    /// seen, and says so. Otherwise it waits a while for it.
    pub(crate) async fn look(
        self: &Arc<Self>,
        look: AgentsLook,
        after: Option<u64>,
        reported: Vec<PlanReading>,
    ) -> bool {
        let mut news = self.news.listen();
        let launcher = Arc::clone(self);
        let asked = look.asked;
        let reading = async move { launcher.read(&look, after.is_none(), &reported).await };
        if asked {
            reading.await;
            return true;
        }
        tokio::spawn(reading);
        if self.catalog.last().is_none() {
            // There is nothing to show before.
            self.catalog.get(|_, _| true, self.discover()).await;
        }
        let has_news = after != Some(*news.borrow_and_update());
        has_news || timeout(HOLD, news.changed()).await.is_ok()
    }

    pub(super) async fn read(&self, look: &AgentsLook, is_new: bool, reported: &[PlanReading]) {
        let asked = Instant::now();
        let is_good = |at: Instant, life: Duration| {
            if look.asked {
                at >= asked
            } else {
                !is_new || at.elapsed() < life
            }
        };
        let read = self.catalog.last().filter(|_| !look.asked);
        let agents = || {
            self.catalog
                .get(|at, _| is_good(at, AGENTS_LIFE), self.discover())
        };
        let (catalog, _) = match read {
            Some((_, known)) => known,
            None => agents().await,
        };
        self.plans.keep_only(|(agent, account)| {
            let here = catalog.get(*agent);
            here.is_some_and(|here| here.accounts.contains(account))
        });

        // Antigravity CLI opens the browser to sign in when it runs without a sign-in, so it runs
        // for its models only when the person asks, and a list that it gave stays.
        let asks_first = |agent: Agent| agent == Agent::Antigravity;
        let wanted =
            look.models.iter().copied().filter(|agent| {
                catalog.get(*agent).is_some() && (look.asked || !asks_first(*agent))
            });
        let models = join_all(wanted.map(|agent| {
            self.read_models(agent, move |at, known| {
                asks_first(agent) && !known.models.is_empty() || is_good(at, MODELS_LIFE)
            })
        }));
        let plans = async {
            let here = catalog.agents();
            let wanted = here.filter(|here| look.usage || look.plans.contains(&here.agent));
            let accounts = wanted.flat_map(AgentHere::with_plan).collect();
            let is_good = |at: Instant| at.elapsed() < PLAN_LIFE || !is_new && !look.usage;
            self.read_plans(accounts, is_good, reported).await;
        };
        let updates = async {
            if look.updates {
                let reading = self.compare_versions(look.asked);
                self.updates
                    .get(|at, _| is_good(at, AGENTS_LIFE), reading)
                    .await;
            }
        };
        tokio::join!(agents(), models, plans, updates);
    }

    /// What the apps show now.
    pub(crate) fn shown(&self, look: &AgentsLook, dosi: Option<AgentChoice>) -> AgentsShown {
        // The count comes first, so that what comes meanwhile is news again.
        let revision = self.news.count();
        let catalog = self.last_catalog().unwrap_or_default();
        let updates = self.updates.last().map(|(_, updates)| updates);
        let checks_updates = updates.is_none() || self.updates.is_being_read();
        let mut updates = updates.unwrap_or_default();
        let agents = Agent::ALL.into_iter().map(|agent| {
            let info = self.info(agent, catalog.get(agent), updates.remove(&agent));
            let is_wanted = look.models.contains(&agent)
                || dosi.as_ref().and_then(|own| own.agent) == Some(agent);
            let models = if is_wanted {
                self.said_models(agent).as_deref().cloned()
            } else {
                None
            };
            let comes = agent != Agent::Antigravity || self.models.of(agent).is_being_read();
            AgentInfo {
                models_pending: is_wanted && info.installed && models.is_none() && comes,
                models,
                ..info
            }
        });
        AgentsShown {
            revision,
            agents: agents.collect(),
            choice: self.choice(),
            dosi,
            checks_updates,
            finds_kodosi: catalog.finds_kodosi,
        }
    }

    fn info(
        &self,
        agent: Agent,
        here: Option<&AgentHere>,
        update: Option<AgentUpdate>,
    ) -> AgentInfo {
        let known = agent.known();
        let accounts = here.map_or(&[][..], |here| &here.accounts);
        let accounts = accounts.iter().map(|account| {
            let (usage, usage_pending) = self.plan_of(agent, account);
            AccountInfo {
                account: account.clone(),
                usage,
                usage_pending,
            }
        });
        let task = lock(&self.tasks).get(&agent).cloned();
        // A failure that came right by another way is over.
        let came_right = |kind| {
            update.as_ref().is_some_and(|update| {
                let is_newest = update.latest_version.is_some() && !update.update_available;
                update.installed_version.is_some() && (kind == AgentTaskKind::Install || is_newest)
            })
        };
        AgentInfo {
            agent,
            program: agent.program().to_owned(),
            installed: here.is_some(),
            accounts: accounts.collect(),
            install: known.install.to_owned(),
            adds_accounts: cfg!(unix) && known.home.is_some(),
            reports_usage: known.plan.is_some(),
            permissions: known.permissions.choices(),
            outputs: known.outputs(),
            default_permissions: known.usual_permissions,
            default_output: known.usual_output(),
            fast: !known.fast.starts.is_empty(),
            chat: agent.has_chat(),
            own_chat: agent.runs_in_chat(),
            dosi: Agent::FOR_DOSI.contains(&agent),
            models: None,
            models_pending: false,
            task: task.filter(|task| task.failure.is_none() || !came_right(task.kind)),
            update,
        }
    }
}
