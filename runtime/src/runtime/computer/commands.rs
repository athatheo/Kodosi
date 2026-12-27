//! The commands that a computer carries out itself.

use std::{path::PathBuf, sync::Arc};

use uuid::Uuid;

use super::{Here, Runtime, terminal};
use crate::{
    Command, Error, Result,
    agents::{AgentStart, AgentTaskKind},
    ids::parse_id,
    protocol::{Reply, WakeTest},
    runtime::commands::run_on_host,
};

impl Here {
    fn runs_here(&self, session: &str) -> bool {
        parse_id(session).is_ok_and(|id| self.hosts(&id))
    }

    /// Where the pictures of a session's chat are on this computer.
    pub(in crate::runtime) fn picture_folders(&self, id: Uuid) -> Vec<PathBuf> {
        self.local.get(&id).map_or_else(Vec::new, |local| {
            let pictures = crate::files::pictures_root(&self.config.data_root);
            vec![local.files.1.clone(), pictures.join(id.to_string())]
        })
    }

    pub(in crate::runtime) fn started_by(&self, request: &str) -> bool {
        self.local
            .values()
            .map(|local| &local.creation)
            .chain(self.creating.values())
            .any(|command| command.request_id() == request)
    }
}

impl Runtime {
    pub(in crate::runtime) fn on_host(&mut self, command: &Command) -> Option<Result<()>> {
        Some(match command {
            Command::CreateSession { .. } => self.create(command.clone()),
            Command::ShowCode { enabled, .. } => {
                if !enabled {
                    self.drop_code_drafts();
                }
                self.here.launcher.tell_ide(*enabled);
                self.result(command);
                Ok(())
            }
            Command::ChangeAgent {
                session_id, change, ..
            } if self.here.runs_here(session_id) => self
                .command_session(command)
                .and_then(|id| self.change_agent_here(id, change))
                .map(|()| self.result(command)),
            Command::ShowChanges { session_id, .. } if self.here.runs_here(session_id) => self
                .command_session(command)
                .and_then(|id| {
                    self.job_capacity()?;
                    self.here.changes_shown(id)
                })
                .map(|shown| self.terminal_job(command, shown)),
            Command::RenameSession {
                session_id, name, ..
            } if self.is_unlisted(session_id) => self.command_session(command).map(|id| {
                self.rename_here(id, name);
                self.publish_catalog();
                self.result(command);
            }),
            Command::ListSessionDetails { after, .. } => {
                let details = terminal::details(&self.local_entries().collect::<Vec<_>>());
                let details_version = self.here.note_details(&details);
                let news = *after != Some(details_version);
                let reply = Reply::Details {
                    details_version,
                    details: news.then_some(details),
                };
                self.reply(command, reply);
                Ok(())
            }
            Command::RestoreSessions { .. } => {
                self.restore_saved();
                self.result(command);
                Ok(())
            }
            Command::Message {
                text,
                from_session_id,
                agent,
                ..
            } => self.send_message(command, text, from_session_id.as_deref(), agent.as_deref()),
            Command::RunInSession {
                command: line,
                agent,
                ..
            } => self.run_in_session(command, line.clone(), agent.clone()),
            Command::BrowserStatus { .. }
            | Command::BrowserCopy { .. }
            | Command::BrowserForget { .. }
            | Command::BrowserClear { .. }
            | Command::BrowserGet { .. }
            | Command::BrowserSet { .. } => self.use_browser_settings(command),
            Command::ScreenStatus { .. } | Command::ScreenAllow { .. } => self.use_screen(command),
            Command::CanvasShow { .. }
            | Command::CanvasBrowse { .. }
            | Command::CanvasDocument { .. } => self.use_canvas(command),
            Command::CanvasDesktop {
                session_id,
                expected_runtime_incarnation_id: incarnation,
                caller,
                tool,
                ..
            } => self.use_desktop(command, session_id, incarnation, *caller, tool),
            Command::Look { look, .. } => {
                if self.here.look.change(*look) {
                    for local in self.here.local.values_mut() {
                        local.record.look = *look;
                    }
                    self.publish_catalog();
                }
                self.result(command);
                Ok(())
            }
            Command::DiscoverConversations { .. }
            | Command::ReadConversation { .. }
            | Command::InspectProvider { .. } => self.provider(command),
            Command::ReadAgents { after, look, .. } => self.read_agents(command, *after, look),
            Command::ChooseAgent { change, .. } => self.choose_agent(command, change),
            Command::InstallAgent { agent, .. } => {
                self.set_up_agent(command, *agent, AgentTaskKind::Install);
                Ok(())
            }
            Command::UpdateAgent { agent, .. } => {
                self.set_up_agent(command, *agent, AgentTaskKind::Update);
                Ok(())
            }
            Command::AddAgentAccount { agent, name, .. } => {
                self.add_agent_account(command, *agent, name)
            }
            Command::ListRepositories { project_id, .. } => {
                self.list_repositories(command, project_id.as_deref())
            }
            Command::ListFolders { path, .. } => self.list_folders(command, path.clone()),
            Command::Sleep { .. } => self.sleep(command),
            Command::KeepAwake { keep_awake, .. } => {
                self.keep_awake(command, *keep_awake);
                Ok(())
            }
            Command::DescribeWake { .. } => self.describe_wake(command),
            Command::SignalWake { sleeper, .. } => self.signal_wake(command, sleeper),
            Command::RecordWakeTest { hardware, woke, .. } => {
                let test = WakeTest {
                    hardware: hardware.clone(),
                    woke: *woke,
                };
                self.record_wake_test(command, test)
            }
            _ => return None,
        })
    }

    /// Whether a session runs here that the server does not know, also not in a moment.
    fn is_unlisted(&self, session: &str) -> bool {
        parse_id(session).is_ok_and(|id| {
            self.here
                .local
                .get(&id)
                .is_some_and(|local| !local.published)
                && !self.publications.publishes(id)
        })
    }

    fn list_repositories(&mut self, command: &Command, project: Option<&str>) -> Result<()> {
        self.job_capacity()?;
        let folders = self.here.repository_folders(project);
        let client = self.network.web().clone();
        let reading =
            async move { Ok(crate::projects::providers::choices(&client, folders).await) };
        self.spawn_for(command, reading, |runtime, command, repositories| {
            runtime.reply(command, Reply::Repositories { repositories });
            Ok(())
        });
        Ok(())
    }

    fn list_folders(&mut self, command: &Command, path: Option<String>) -> Result<()> {
        self.job_capacity()?;
        let home = self.here.config.home.clone();
        let recent = if path.is_none() {
            self.here.recent.with(self.here.running_folders())
        } else {
            Vec::new()
        };
        let listing = crate::folders::list(home, path, recent);
        self.spawn_for(command, listing, |runtime, command, folders| {
            runtime.reply(command, Reply::Folders { folders });
            Ok(())
        });
        Ok(())
    }

    fn run_in_session(
        &mut self,
        command: &Command,
        line: Option<String>,
        agent: Option<AgentStart>,
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.job_capacity()?;
        let (terminal, folder, name) = self
            .here
            .local
            .get(&id)
            .map(|local| {
                (
                    local.terminal.clone(),
                    local.record.directory.clone().map(PathBuf::from),
                    local.name.clone(),
                )
            })
            .ok_or_else(|| Error::Text(run_on_host()))?;
        let launcher = Arc::clone(&self.here.launcher);
        self.terminal_job(command, async move {
            let is_agent = agent.is_some();
            let launch = match (line, agent) {
                (Some(line), None) => launcher.own_line(&line, None),
                (None, Some(agent)) => launcher
                    .line(&agent, &name, None)
                    .await
                    .map_err(Error::Invalid)?,
                _ => {
                    return Err(Error::Invalid(
                        "Run either a command or an agent.".to_owned(),
                    ));
                }
            };
            launcher.prepare(&launch, folder).await;
            terminal.run(launch.line).await?;
            if is_agent {
                terminal.chat.opens_in(launch.opens_in).await;
            }
            Ok(())
        });
        Ok(())
    }
}
