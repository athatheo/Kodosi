//! A new session, from the command that asks for one until it stands among the others.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use uuid::Uuid;

use super::{
    Here, Runtime,
    branch::Branch,
    local::{Local, StartedSession},
    restore::{Saved, Unfinished},
};
use crate::{
    Command, Error, EventBody, Result, agents::RunningAgent, ids::parse_id, protocol::Reply,
    provider::ConversationIdentity, terminal::SessionChange,
};

mod start;

use start::Start;
pub(super) use start::{Restored, shell};

impl Here {
    /// Whether a session shows this conversation, or is made for it now.
    fn has_open(&self, saved: &ConversationIdentity) -> bool {
        let mut running = self.local.values();
        let mut made = self.creating.values();
        running.any(|local| local.conversation.shows(&saved.native_conversation_id))
            || made.any(|command| {
                matches!(command, Command::CreateSession { resume: Some(own), .. } if own == saved)
            })
    }

    fn running_agent(&self, terminal: &str) -> Result<Option<RunningAgent>> {
        let local = self
            .local
            .get(&parse_id(terminal)?)
            .filter(|local| local.comes_back())
            .ok_or(Error::NotFound)?;
        Ok(local.agent().map(|agent| RunningAgent {
            agent,
            account_folder: local.program.account_folder.clone(),
            settings: local.record.settings.as_deref().cloned(),
            pending: local.record.pending.as_deref().cloned(),
        }))
    }
}

impl Runtime {
    fn answer_created(&mut self, command: &Command, id: Uuid) {
        let session_id = id.to_string();
        self.reply(command, Reply::Created { session_id });
    }

    pub(super) fn create(&mut self, command: Command) -> Result<()> {
        let request = command.request_id();
        let existing = self.here.local.iter().find_map(|(id, local)| {
            (local.creation.request_id() == request).then_some((*id, &local.creation))
        });
        if let Some((id, existing)) = existing {
            if existing != &command {
                return Err(Error::Invalid(
                    "request ID was reused for another session".to_owned(),
                ));
            }
            self.publish_catalog();
            self.answer_created(&command, id);
            return Ok(());
        }
        let like = self.can_start(&command)?;
        self.begin_creation(command, like, Restored::default())
            .map(drop)
    }

    pub(super) fn can_start(&self, command: &Command) -> Result<Option<RunningAgent>> {
        let Command::CreateSession { resume, like, .. } = command else {
            return Err(Error::Invalid("expected session creation".to_owned()));
        };
        if let Some(saved) = resume
            && self.here.has_open(saved)
        {
            return Err(Error::Refused(crate::provider::still_open()));
        }
        let like = match like {
            Some(terminal) => self.here.running_agent(terminal)?,
            None => None,
        };
        self.room_for_terminal()?;
        Ok(like)
    }

    fn room_for_terminal(&self) -> Result<()> {
        if !self.here.has_room() {
            return Err(Error::Busy);
        }
        self.job_capacity()
    }

    pub(super) fn begin_creation(
        &mut self,
        command: Command,
        like: Option<RunningAgent>,
        restored: Restored,
    ) -> Result<Uuid> {
        self.room_for_terminal()?;
        let id = Uuid::now_v7();
        let files = restored.files.unwrap_or(id);
        let folder = crate::files::files_root(&self.here.config.data_root).join(files.to_string());
        self.postpone_restart();
        let mut effective = command;
        let mut implicit = false;
        if restored.files.is_none()
            && let Command::CreateSession {
                working_dir,
                project_id: Some(project),
                resume: None,
                ..
            } = &mut effective
            && working_dir.is_none()
            && let Some(user) = self.scope.user.as_deref()
        {
            *working_dir = self.here.project_folders.get(user, project);
            implicit = working_dir.is_some();
        }
        self.here.creating.insert(id, effective.clone());
        let start = Start {
            id,
            command: effective,
            like,
            restored,
            files: folder.clone(),
            chat: self.here.links.room(id, folder.clone()),
            look: self.here.look.watch(),
            changes: self.changes.clone(),
            config: self.here.config.clone(),
            launcher: Arc::clone(&self.here.launcher),
            services: self.here.services.clone(),
            cleanup: self.here.cleanup.clone(),
        };
        self.spawn(start.run(), move |runtime, result, current| {
            runtime.created(id, (files, folder), implicit, result, current);
        });
        Ok(id)
    }

    fn created(
        &mut self,
        id: Uuid,
        files: (Uuid, PathBuf),
        implicit: bool,
        result: Result<StartedSession>,
        current: bool,
    ) {
        let Some(mut command) = self.here.creating.remove(&id) else {
            return;
        };
        if implicit && let Command::CreateSession { working_dir, .. } = &mut command {
            *working_dir = None;
        }
        let earlier = self.here.restore.brings_back(id);
        let result = if current || earlier.is_some() {
            result
        } else {
            Err(Error::Stale)
        };
        let kept = result.and_then(|started| self.keep_started(id, files, &command, started));
        if let Err(error) = kept {
            self.error(&command, &error);
            self.here.links.retire(id);
            if let Some(earlier) = earlier {
                self.end_publication(earlier.id, earlier.run);
            }
            if let Some(message) = self.here.restore.failed(id, &error) {
                self.tell_apps(&EventBody::SessionNotice { message });
            }
        }
    }

    fn keep_started(
        &mut self,
        id: Uuid,
        files: (Uuid, PathBuf),
        command: &Command,
        mut started: StartedSession,
    ) -> Result<()> {
        let Command::CreateSession {
            name, project_id, ..
        } = command
        else {
            return Err(Error::Stale);
        };
        let terminal = started.terminal.take().ok_or(Error::Stopped)?;
        if terminal.is_closed() {
            return Err(Error::Text(text!(
                "The process exited before its terminal was ready."
            )));
        }
        if let Some(line) = started.launch.take() {
            if line.opens_in.is_some() {
                self.faces.prepare_chat(&id.to_string());
            }
            let launcher = Arc::clone(&self.here.launcher);
            let session = terminal.clone();
            let folder = started.directory.clone();
            let changes = self.changes.clone();
            tokio::spawn(async move {
                launcher.prepare(&line, Some(folder)).await;
                drop(session.start_is_prepared());
                if line.opens_in.is_some() {
                    drop(changes.send(SessionChange::Prepared(id)).await);
                }
            });
        }
        let folder = &started.directory;
        let mut local = Local::new(terminal, command.clone(), files);
        name.clone_into(&mut local.name);
        local.access.project.clone_from(project_id);
        local.record.directory = Some(folder.to_string_lossy().into_owned());
        local.record.look = self.here.look.now();
        let mut unfinished = None;
        if let Some(saved) = self.here.restore.came_back(id) {
            let elsewhere = started.elsewhere;
            unfinished = self.here.restore.unfinished(&saved).filter(|_| !elsewhere);
            if elsewhere && let Some(original) = &saved.folder {
                local.program.note = Some(text!(
                    "The folder {folder} is missing. Reopen Kodosi when it's back, or press Return to run the command here.",
                    folder = crate::paths::name(original)
                ));
                if !saved.lacks_folder
                    && let Some(message) = self.here.restore.lacks_folder()
                {
                    self.tell_apps(&EventBody::SessionNotice { message });
                }
            }
            if elsewhere || saved.conversation.is_some() {
                local.conversation.returns_with(Saved {
                    lacks_folder: elsewhere,
                    ..saved.clone()
                });
            }
            bring_back(saved, &mut local, folder);
        } else {
            self.here.recent.remember(&folder.to_string_lossy());
        }
        if let Some(tree) = started.worktree.take() {
            local.branch = Some(Branch::new(tree, &local.files.1));
        }
        let resumes = (unfinished == Some(Unfinished::Continue))
            .then(|| local.terminal.await_resume().ok())
            .flatten();
        self.here.local.insert(id, local);
        match resumes {
            Some(token) => self.here.restart.continue_when_ready(id, token),
            None if unfinished.is_some() => self.here.offer_continue(id),
            None => {}
        }
        self.count_branch(id);
        self.apply_wanted();
        self.publish_catalog();
        self.answer_created(command, id);
        self.hear_terminal(id);
        self.publish_locals();
        Ok(())
    }
}

/// What the session had before this computer stopped.
fn bring_back(saved: Saved, local: &mut Local, folder: &Path) {
    local.restored_from = Some(saved.earlier());
    local.terminal.canvas.restore(saved.on_canvas, saved.id);
    local.wanted = saved.sharing;
    let tree = saved.worktree.filter(|tree| folder.starts_with(&tree.path));
    local.branch = tree.map(|tree| Branch::new(tree, &local.files.1));
}
