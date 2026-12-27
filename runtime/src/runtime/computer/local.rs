//! A session that runs on this computer, from its first command to its last file.

use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio::sync::watch;
use uuid::Uuid;

use super::{
    Runtime, branch,
    entry::{describe, newcomer},
    messages, restore,
};
use crate::{
    Command,
    agents::{Agent, AgentSettings, Launch, Launcher},
    chat::ChatAgent,
    network::{Earlier, LocalPublication, TerminalStatus, ToPublish},
    protocol::{Joined, SessionEntry, SessionStatus},
    runtime::lists::Lists,
    terminal::{TerminalLook, TerminalMetadata, TerminalSession},
    text::Text,
};

/// What this computer knows of one of its sessions. Its entry is put together from this.
pub(super) struct Local {
    pub(super) terminal: TerminalSession,
    /// What it last said itself.
    pub(super) record: TerminalMetadata,
    /// Whether its shell waits for a command, as it last said.
    pub(super) prompt: bool,
    pub(super) name: String,
    pub(super) access: Access,
    pub(super) joined: Option<Joined>,
    pub(super) program: Program,
    pub(super) closing: bool,
    pub(super) restored_from: Option<Earlier>,
    pub(super) creation: Command,
    pub(super) published: bool,
    pub(super) branch: Option<branch::Branch>,
    pub(super) wanted: Option<restore::Sharing>,
    pub(super) conversation: restore::Conversation,
    pub(super) shared: watch::Sender<TerminalStatus>,
    pub(super) files: (Uuid, PathBuf),
}

/// Who else has a session: the members of a project, or people.
#[derive(Default)]
pub(super) struct Access {
    pub(super) project: Option<String>,
    pub(super) project_sequence: u64,
    pub(super) people: Vec<String>,
}

impl Access {
    pub(super) fn is_shared(&self) -> bool {
        self.project.is_some() || !self.people.is_empty()
    }

    /// Nobody else has the session any more. The number of the last choice of a project stays, so
    /// that an older choice which the owner once signed never counts again.
    pub(super) fn end(&mut self) {
        *self = Self {
            project_sequence: self.project_sequence,
            ..Self::default()
        };
    }

    pub(super) fn has(&self, person: &str) -> bool {
        self.people.iter().any(|user| user == person)
    }

    pub(super) fn project_id(&self) -> Option<Uuid> {
        Uuid::parse_str(self.project.as_deref()?).ok()
    }
}

/// What this computer found out about the program that runs in a session.
#[derive(Default)]
pub(super) struct Program {
    /// It started without the note from Kodosi.
    pub(super) outside: bool,
    /// Why the agent did not start or its chat cannot open.
    pub(super) note: Option<Text>,
    /// The folder of the account that it uses.
    pub(super) account_folder: Option<PathBuf>,
    /// The settings that someone changed since it started.
    pub(super) changed: AgentSettings,
}

impl Local {
    /// A session whose terminal just opened.
    pub(super) fn new(
        terminal: TerminalSession,
        creation: Command,
        files: (Uuid, PathBuf),
    ) -> Self {
        let repository_dir = terminal.record.borrow().repository_dir.clone();
        Self {
            terminal,
            record: TerminalMetadata {
                repository_dir,
                ..TerminalMetadata::default()
            },
            prompt: false,
            name: String::new(),
            access: Access::default(),
            joined: None,
            program: Program::default(),
            closing: false,
            restored_from: None,
            creation,
            published: false,
            branch: None,
            wanted: None,
            conversation: restore::Conversation::default(),
            shared: watch::Sender::default(),
            files,
        }
    }

    /// Whom `owner` shares the session with, to share it again when they are back.
    pub(super) fn sharing(&self, owner: Option<&str>) -> Option<restore::Sharing> {
        self.wanted.clone().or_else(|| {
            let owner = owner?.to_owned();
            self.access.is_shared().then(|| restore::Sharing {
                owner,
                project: self.access.project.clone(),
                people: self.access.people.clone(),
            })
        })
    }

    /// How the session stands in the list. `owner` and `device` are this person and this computer.
    pub(super) fn entry(
        &self,
        id: Uuid,
        owner: Option<&str>,
        device: Option<&str>,
        lists: &Lists,
    ) -> SessionEntry {
        let project = self.access.project.as_deref();
        let mut entry = SessionEntry {
            id: id.to_string(),
            incarnation_id: self.terminal.incarnation_id.to_string(),
            name: self.name.clone(),
            is_owner: true,
            owner_user_id: owner.map(str::to_owned),
            host_device_id: device.filter(|_| self.published).map(str::to_owned),
            status: if self.closing {
                SessionStatus::Closing
            } else {
                SessionStatus::Running
            },
            project_id: self.access.project.clone(),
            project_name: project.and_then(|id| lists.project_name(id)),
            shared_with: self.access.people.clone(),
            restored_from: self.restored_from.map(|earlier| earlier.id.to_string()),
            joined: self.joined.clone(),
            prompt: self.prompt,
            program_outside: self.program.outside,
            program_note: self.program.note.clone(),
            window: self.terminal.canvas.desktop.window(),
            ..SessionEntry::default()
        };
        describe(&mut entry, self.record.clone());
        entry
    }

    /// Takes over what its terminal says now. Gives back what it said before, if that changed.
    pub(super) fn hear(
        &mut self,
        look: TerminalLook,
        me: Option<&str>,
    ) -> Option<TerminalMetadata> {
        let mut record = self.terminal.record.borrow().clone();
        // The terminal takes these two over in its own time, and the list shows them at once.
        record.canvas = self.terminal.canvas.current().map(Box::new);
        record.look = look;
        let prompt = *self.terminal.prompt.borrow();
        if record == self.record && prompt == self.prompt {
            return None;
        }
        let (before, now) = (&self.record.connected_users, &record.connected_users);
        if let joined @ Some(_) = newcomer(before, now, me) {
            self.joined = joined;
        }
        if record.face.is_some() {
            self.program.note = None;
        }
        self.prompt = prompt;
        Some(std::mem::replace(&mut self.record, record))
    }

    /// Another program runs now, or none. What belonged to the one before goes.
    pub(super) fn program_changed(&mut self, launcher: &Arc<Launcher>) {
        let none = self.record.program.is_none();
        self.conversation
            .program_changed(none, tokio::time::Instant::now());
        self.terminal.chat.forget_app_plan();
        self.terminal.canvas.desktop.decide_with(launcher, None);
        self.program = Program::default();
    }

    /// The agent that runs in it.
    pub(super) fn agent(&self) -> Option<Agent> {
        Agent::named(self.record.program.as_deref()?)
    }

    pub(super) fn takes_messages(&self) -> bool {
        self.comes_back()
            && messages::takes_messages(self.record.program.as_deref(), self.record.status.as_ref())
    }

    pub(super) fn stop(
        &self,
        comes_back: bool,
        remove_branch: bool,
    ) -> impl Future<Output = ()> + use<> {
        let terminal = self.terminal.clone();
        let canvas = terminal.canvas.end(!comes_back);
        let branch = self
            .branch
            .as_ref()
            .map(|branch| branch.finish(remove_branch));
        let files = (!comes_back).then(|| self.files.1.clone());
        async move {
            let stopped = terminal.close().await;
            canvas.await;
            if stopped.is_err() {
                return;
            }
            if let Some(branch) = branch {
                branch.await;
            }
            if let Some(files) = files {
                remove_session_files(files).await;
            }
        }
    }

    pub(super) fn comes_back(&self) -> bool {
        !self.terminal.is_closed() && !self.closing
    }

    pub(super) fn ran(&self, agent: Agent, settings: AgentSettings) -> AgentSettings {
        match self.terminal.chat.linked().borrow().as_ref() {
            Some(ChatAgent {
                runs: Some(runs), ..
            }) if runs.agent == agent => settings.ran(&runs.settings),
            _ => settings,
        }
    }

    /// Adds what this computer knows about the program to the terminal's record, unless another
    /// program runs by now.
    pub(super) fn describe(&self, change: impl FnOnce(&mut TerminalMetadata)) {
        self.terminal.record.send_if_modified(|record| {
            if record.program != self.record.program {
                return false;
            }
            let before = record.clone();
            change(record);
            *record != before
        });
    }

    pub(super) fn set_project(
        &mut self,
        id: Uuid,
        project: Option<String>,
        mentions: &mut messages::Mentions,
    ) {
        if self.access.project != project {
            mentions.forget(id);
            self.access.project = project;
        }
    }

    /// The shared browser uses the owner's own sign-ins only while nobody else sees the session.
    pub(super) fn tell_canvas_who_shares(&self) {
        self.terminal.canvas.set_shared(self.access.is_shared());
    }

    pub(super) fn publication(&self, id: Uuid) -> ToPublish {
        ToPublish {
            session: LocalPublication {
                session_id: id,
                incarnation_id: self.terminal.incarnation_id,
                name: self.name.clone(),
                project_id: self.access.project_id(),
                project_sequence: self.access.project_sequence,
                shared_with: if self.access.project.is_some() {
                    BTreeSet::new()
                } else {
                    self.access.people.iter().cloned().collect()
                },
                restored_from: self.restored_from,
                dosi: false,
            },
            requests: self.terminal.host_requests.clone(),
            output: self.terminal.output(),
            status: self.shared.subscribe(),
        }
    }
}

pub(super) struct StartedSession {
    pub(super) cleanup: tokio_util::task::TaskTracker,
    pub(super) terminal: Option<TerminalSession>,
    pub(super) launch: Option<Launch>,
    pub(super) elsewhere: bool,
    pub(super) directory: PathBuf,
    pub(super) worktree: Option<crate::worktree::Worktree>,
}

impl Drop for StartedSession {
    fn drop(&mut self) {
        let terminal = self.terminal.take();
        let worktree = self.worktree.take();
        if terminal.is_some() || worktree.is_some() {
            self.cleanup.spawn(async move {
                if let Some(terminal) = terminal
                    && terminal.close().await.is_err()
                {
                    return;
                }
                if let Some(worktree) = worktree {
                    crate::worktree::remove_unchanged(worktree).await;
                }
            });
        }
    }
}

pub(super) fn canvas_folder(files: &Path) -> PathBuf {
    files.with_extension("canvas")
}

async fn remove_session_files(files: PathBuf) {
    remove_files(canvas_folder(&files)).await;
    remove_files(files).await;
}

pub(super) async fn keep_files(data_root: &Path, returning: HashSet<Uuid>) {
    let root = crate::files::files_root(data_root);
    drop(
        tokio::task::spawn_blocking(move || {
            for folder in std::fs::read_dir(root).into_iter().flatten().flatten() {
                let kept = folder
                    .file_name()
                    .to_str()
                    .and_then(|name| {
                        Uuid::parse_str(name.strip_suffix(".canvas").unwrap_or(name)).ok()
                    })
                    .is_some_and(|id| returning.contains(&id));
                if !kept {
                    drop(std::fs::remove_dir_all(folder.path()));
                }
            }
        })
        .await,
    );
}

pub(super) async fn remove_files(folder: PathBuf) {
    drop(tokio::task::spawn_blocking(move || std::fs::remove_dir_all(folder)).await);
}

impl Runtime {
    pub(super) async fn stop_locals(&self) {
        for (&id, local) in &self.here.local {
            let returning = local.comes_back();
            self.here
                .cleanup
                .spawn(local.stop(returning, !returning && self.here.unused_branch(id, local)));
        }
        self.here.cleanup.close();
        self.here.cleanup.wait().await;
    }

    pub(super) fn ended(&mut self, id: Uuid) {
        self.here.links.retire(id);
        self.faces.finish(&id.to_string());
        self.drafts.forget(&id.to_string());
        self.here.mentions.forget(id);
        self.here.agent_changes.forget(id);
        if let Some(local) = self.here.local.remove(&id) {
            self.here
                .cleanup
                .spawn(local.stop(false, self.here.unused_branch(id, &local)));
            self.publications.retire(id, local.published);
        }
        self.publish_catalog();
        self.retire_publications();
    }
}
