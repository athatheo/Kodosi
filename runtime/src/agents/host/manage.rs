//! Installs the agents of this computer and brings them up to date.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use futures_util::future::join_all;
use tokio::time::timeout;

use super::{
    Launcher,
    kept::lock,
    shell::{self, Facts, quiet_command},
};
use crate::agents::{Agent, AgentTask, AgentTaskFailure, AgentTaskKind, AgentUpdate};

mod commands;
mod failure;
mod setup;
mod versions;

use commands::{CommandSpec, Route};
use failure::{failure, failure_text, not_on_path, read_tail};
pub(super) use versions::{
    Current, is_higher, major_of, newest_release, package_version, page, version_in,
};

const NEWEST_LIFE: Duration = Duration::from_mins(30);
const PROBE_RETRY: Duration = Duration::from_mins(1);
const TASK_TIMEOUT: Duration = Duration::from_mins(5);

/// The file of a program. Another one, or another state of it, can give other answers.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Program {
    file: PathBuf,
    changed: Option<SystemTime>,
    bytes: u64,
    package_changed: Option<SystemTime>,
}

impl Program {
    pub(super) fn of(found: &Path, home: &Path, agent: Agent) -> Self {
        let file = kodosi_os::fs::canonicalize(found).unwrap_or_else(|_| found.to_owned());
        let facts = std::fs::metadata(&file).ok();
        let packages = (agent == Agent::Copilot).then(|| home.join(".copilot/pkg"));
        let packages = packages.and_then(|folder| std::fs::metadata(folder).ok());
        Self {
            changed: facts.as_ref().and_then(|facts| facts.modified().ok()),
            bytes: facts.map_or(0, |facts| facts.len()),
            package_changed: packages.and_then(|facts| facts.modified().ok()),
            file,
        }
    }
}

impl Launcher {
    /// What an agent prints for one argument, such as its version. It is asked again when its
    /// program changed. Copilot's program starts another one, so its answer never lasts.
    pub(super) async fn answer(
        &self,
        facts: &Facts,
        agent: Agent,
        argument: &'static str,
    ) -> Option<String> {
        let found = facts.executable(agent.program())?;
        let by = Program::of(&found, &self.home, agent);
        let reading = async {
            let text = facts.run(&found, &[argument]).await;
            (by.clone(), text.filter(|text| !text.trim().is_empty()))
        };
        let lasts = |text: &Option<String>| agent != Agent::Copilot && text.is_some();
        let kept = self.answers.of((agent, argument));
        let (_, text) = kept
            .get(
                |at, (program, text)| *program == by && (lasts(text) || at.elapsed() < PROBE_RETRY),
                reading,
            )
            .await;
        text
    }

    pub(super) async fn installed_version(&self, facts: &Facts, agent: Agent) -> Option<String> {
        let text = self.answer(facts, agent, "--version").await?;
        (agent.known().version_in)(&text)
    }

    async fn current(&self, facts: &Facts, agent: Agent) -> Current {
        let program = facts.executable(agent.program());
        Current {
            version: self.installed_version(facts, agent).await,
            route: program.map_or(Route::Native, |program| Route::of(&program)),
            channel: versions::channel(&self.home, agent),
        }
    }

    async fn newest(&self, agent: Agent, now: &Current, asked: bool) -> Option<String> {
        let since = Instant::now();
        let reading = async {
            let version = versions::newest(agent, now).await;
            (now.clone(), version)
        };
        let kept = self.newest.of(agent);
        let (_, version) = kept
            .get(
                |at, (before, _)| {
                    before == now
                        && if asked {
                            at >= since
                        } else {
                            at.elapsed() < NEWEST_LIFE
                        }
                },
                reading,
            )
            .await;
        version
    }

    /// The versions of the installed agents beside the newest ones.
    pub(super) async fn compare_versions(&self, asked: bool) -> HashMap<Agent, AgentUpdate> {
        if asked {
            self.answers.keep_only(|_| false);
        }
        let facts = &shell::facts(&self.shell, false).await;
        let installed = Agent::ALL
            .into_iter()
            .filter(|agent| facts.has(agent.program()));
        let compared = join_all(installed.map(|agent| async move {
            let now = self.current(facts, agent).await;
            let latest_version = self.newest(agent, &now, asked).await;
            let versions = now.version.as_deref().zip(latest_version.as_deref());
            let update = AgentUpdate {
                update_available: versions
                    .is_some_and(|(now, newest)| (agent.known().is_newer)(now, newest)),
                can_update: facts.executable(agent.program()).is_some(),
                installed_version: now.version,
                latest_version,
            };
            (agent, update)
        }));
        compared.await.into_iter().collect()
    }

    /// Whether an agent is installed or updated now.
    pub(crate) fn sets_up(&self) -> bool {
        let tasks = lock(&self.tasks);
        tasks.values().any(|task| task.failure.is_none())
    }

    /// Installs or updates an agent beside the caller, unless Kodosi is at it already.
    pub(crate) fn set_up(self: &Arc<Self>, agent: Agent, kind: AgentTaskKind) {
        let runs = |task: &AgentTask| task.failure.is_none();
        let mut tasks = lock(&self.tasks);
        if tasks.get(&agent).is_some_and(runs) {
            return;
        }
        let failure = None;
        tasks.insert(agent, AgentTask { kind, failure });
        drop(tasks);
        self.news.tell();
        let launcher = Arc::clone(self);
        tokio::spawn(async move {
            let failure = launcher.carry_out(agent, kind).await.err();
            // The new version shows when the task goes.
            if launcher.updates.last().is_some() {
                let comparing = launcher.compare_versions(false);
                launcher.updates.get(|_, _| false, comparing).await;
            }
            let mut tasks = lock(&launcher.tasks);
            match failure {
                None => drop(tasks.remove(&agent)),
                failure => drop(tasks.insert(agent, AgentTask { kind, failure })),
            }
            drop(tasks);
            launcher.news.tell();
        });
    }

    async fn carry_out(&self, agent: Agent, kind: AgentTaskKind) -> Result<(), AgentTaskFailure> {
        let facts = shell::facts(&self.shell, true).await;
        let now = match kind {
            AgentTaskKind::Install => None,
            AgentTaskKind::Update => Some(self.current(&facts, agent).await),
        };
        let spec = match &now {
            None => commands::install(agent, &self.home, &facts).await?,
            Some(now) => commands::update(agent, &self.home, &facts, now).await?,
        };
        self.run(agent, kind, &facts, &spec).await?;

        self.answers.keep_only(|(of, _)| *of != agent);
        self.models.keep_only(|of| *of != agent);
        self.catalog.get(|_, _| false, self.discover()).await;
        let facts = shell::facts(&self.shell, false).await;
        let runs = self.answer(&facts, agent, "--version").await;
        let version = runs.as_deref().and_then(agent.known().version_in);
        let worked = match now {
            None => runs.is_some(),
            Some(before) if before.version.is_none() => runs.is_some(),
            // It stayed at the newest version that there is.
            Some(before) if version == before.version => {
                let newest = self.newest.of(agent).last();
                newest.is_some_and(|(at, (of, newest))| {
                    of == before && newest == version && at.elapsed() < NEWEST_LIFE
                })
            }
            Some(before) => {
                let versions = before.version.zip(version);
                versions.is_some_and(|(before, now)| (agent.known().is_newer)(&before, &now))
            }
        };
        if worked {
            return Ok(());
        }
        let gone = facts.executable(agent.program()).is_none();
        Err(AgentTaskFailure {
            message: if kind == AgentTaskKind::Install && gone {
                not_on_path(agent, &self.home)
            } else {
                failure_text(agent, kind)
            },
            command: Some(spec.typed),
        })
    }

    async fn run(
        &self,
        agent: Agent,
        kind: AgentTaskKind,
        facts: &Facts,
        spec: &CommandSpec,
    ) -> Result<(), AgentTaskFailure> {
        let mut command = quiet_command(&spec.program, facts.path.as_deref());
        command
            .args(&spec.args)
            .current_dir(&self.home)
            .env("NONINTERACTIVE", "1")
            .envs(spec.env.iter().map(|(name, value)| (name, value)))
            .stderr(std::process::Stdio::piped());
        let mut helper = kodosi_os::process::spawn_helper(&mut command).map_err(|error| {
            tracing::warn!(%error, agent = agent.name(), ?kind, "failed to spawn agent task");
            failure_text(agent, kind)
        })?;
        let (stdout, stderr) = (helper.child.stdout.take(), helper.child.stderr.take());
        let ended = timeout(TASK_TIMEOUT, async {
            let (out, err) = tokio::join!(read_tail(stdout), read_tail(stderr));
            (out, err, helper.wait().await)
        });
        let Ok((out, err, status)) = ended.await else {
            tracing::warn!(agent = agent.name(), ?kind, "agent task timed out");
            let agent = agent.label();
            return Err(AgentTaskFailure {
                message: match kind {
                    AgentTaskKind::Install => {
                        text!("Installing {agent} took too long.", agent = agent)
                    }
                    AgentTaskKind::Update => {
                        text!("Updating {agent} took too long.", agent = agent)
                    }
                },
                command: Some(spec.typed.clone()),
            });
        };
        let status = status.map_err(|error| {
            tracing::warn!(%error, agent = agent.name(), ?kind, "agent task wait failed");
            failure_text(agent, kind)
        })?;
        if status.success() {
            return Ok(());
        }
        tracing::warn!(
            agent = agent.name(),
            ?kind,
            code = ?status.code(),
            stderr = %err.trim(),
            stdout = %out.trim(),
            "agent task failed"
        );
        Err(failure(agent, kind, &err, &out, spec.typed.clone()))
    }
}
