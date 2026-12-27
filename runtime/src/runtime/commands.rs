//! What each command does, or where it goes.

use std::{borrow::Cow, collections::HashSet, path::PathBuf, time::Duration};

use super::{Client, Origin, Runtime};
use crate::{
    Command, CommandEnvelope, Error, EventBody, Result,
    files::SentFile,
    ids::parse_id,
    projects::Action,
    protocol::{AppLifecycle, DraftPlace, PowerBusy, Reply},
};

// Android cuts an app's network access five seconds after the app moves to the background.
const BACKGROUND_GRACE: Duration = Duration::from_secs(3);

impl Runtime {
    pub(super) fn command(&mut self, envelope: &CommandEnvelope, client: Client) {
        let command = self.named(&envelope.command);
        let command = command.as_ref();
        let rejected = |error: Error| match command {
            Command::ChatSend { .. }
            | Command::CanvasMark { .. }
            | Command::DosiSend { .. }
            | Command::Paste { .. } => error.before_send(),
            _ => error,
        };
        let answered = crate::protocol::answers(command.operation());
        if answered && let Err(error) = self.clients.expect_answer(command.request_id(), &client) {
            self.refuse(command, client.id, &rejected(error));
            return;
        }
        let app_only = command
            .only_from_the_app()
            .filter(|_| client.origin != Origin::App);
        let outcome = if self.is_stale(envelope) && !command.is_about_the_client() {
            Err(Error::Stale)
        } else if let Some(reason) = app_only {
            Err(Error::Invalid(reason.to_owned()))
        } else {
            self.admit(command, envelope.computer.as_deref(), client)
        };
        if let Err(error) = outcome {
            if answered {
                self.error(command, &rejected(error));
            } else {
                tracing::debug!(%error, operation = command.operation(), "a message that gets no answer went nowhere");
            }
        }
    }

    /// Whether a command was meant for another account than the one that is signed in now.
    pub(super) fn is_stale(&self, envelope: &CommandEnvelope) -> bool {
        envelope.account_epoch != self.scope.epoch || envelope.account_user_id != self.scope.user
    }

    pub(super) fn named<'a>(&self, command: &'a Command) -> Cow<'a, Command> {
        match command {
            Command::CreateSession { name, .. } if name.is_empty() => {
                let mut named = command.clone();
                if let Command::CreateSession { name, .. } = &mut named {
                    *name = crate::names::new_session(&self.session_names());
                }
                Cow::Owned(named)
            }
            _ => Cow::Borrowed(command),
        }
    }

    fn session_names(&self) -> HashSet<&str> {
        let there = self.remotes.all().map(|remote| remote.listed.name.as_str());
        there.chain(self.here.names()).collect()
    }

    /// Carries out a command, also one that is about the client itself.
    pub(super) fn apply_for(&mut self, command: &Command, client: &Client) -> Result<()> {
        match command {
            Command::OpenRemote { session_id, .. } => {
                self.open_view(parse_id(session_id)?, command, client)
            }
            Command::PipeOpen {
                session_id,
                pipe,
                key,
                ..
            } => {
                self.open_pipe(parse_id(session_id)?, parse_id(pipe)?, key, client)?;
                self.result(command);
                self.keep_pipes();
                Ok(())
            }
            Command::SpeechOpen { .. }
            | Command::SpeechSave { .. }
            | Command::SpeechFeed { .. } => self.speech_command(command, client),
            Command::MeetingStart { .. }
            | Command::MeetingHeard { .. }
            | Command::MeetingStop { .. }
            | Command::MeetingControl { .. }
            | Command::MeetingReply { .. } => self.meeting_command(command, client),
            Command::DisconnectRemote { session_id, .. } => {
                self.release_view(parse_id(session_id)?, client.id);
                self.result(command);
                Ok(())
            }
            Command::Shows {
                session_ids,
                dosi,
                project_id,
                watching,
                on_screen,
                ..
            } => {
                self.see(
                    client.id,
                    super::sessions::attention::Shown {
                        lifetime: client.lifetime.clone(),
                        ids: session_ids.iter().cloned().collect(),
                        dosi: *dosi,
                        project: project_id.clone(),
                        watching: *watching,
                        on_screen: *on_screen,
                    },
                );
                self.result(command);
                Ok(())
            }
            Command::Presence { state, .. } => {
                self.freshen_dosi();
                self.attention
                    .present(client.id, *state, client.lifetime.clone());
                self.attend();
                self.result(command);
                Ok(())
            }
            _ => self.apply(command),
        }
    }

    pub(super) fn apply(&mut self, command: &Command) -> Result<()> {
        if let Some(done) = self.on_host(command) {
            return done;
        }
        match command {
            Command::ListSessions { .. } => {
                self.refresh_details();
                if self.scope.user.is_some() {
                    self.job_capacity()?;
                    self.network_command(command.clone());
                } else {
                    self.result(command);
                }
            }
            Command::SuggestBranch { .. } => {
                let branch = crate::names::new_branch(&self.session_names());
                self.reply(command, Reply::Branch { branch });
            }
            Command::RenameSession { .. } => self.rename(command)?,
            Command::Input { text, enter, .. } => self.send_input(command, text, *enter)?,
            Command::ChangeAgent { change, .. } => self.change_agent(command, change)?,
            Command::Paste {
                text,
                pictures,
                files,
                ..
            } => self.paste(command, text.clone(), pictures.clone(), files)?,
            Command::Read {
                history,
                conversation,
                ..
            } => self.read(command, *history, *conversation)?,
            Command::CanvasAsk {
                session_id,
                request,
                ..
            } => {
                let canvas = self.canvas_to_ask(session_id, request.changes_control())?;
                self.canvas_job(command, canvas.ask(request.clone()));
            }
            Command::CanvasAttach {
                session_id,
                path,
                page,
                ..
            } => {
                let canvas = self.canvas_to_ask(session_id, false)?;
                let (path, page) = (PathBuf::from(path), *page);
                self.canvas_job(command, async move {
                    let file = SentFile::read(path, false).await?;
                    let key = canvas.attach(file, page).await?;
                    Ok(crate::canvas::CanvasAnswer::Shown { key })
                });
            }
            Command::CanvasMark { .. } => self.mark_canvas(command)?,
            Command::PipeClose { pipe, .. } => {
                self.pipes.close(parse_id(pipe)?);
            }
            Command::ChatSend { .. } => self.send_to_chat(command)?,
            Command::ChatPicture {
                pipe, name, small, ..
            } => self.fetch_picture(command, parse_id(pipe)?, name, *small)?,
            Command::ListCodeDrafts { .. } => {
                let ids = self.sessions_with_code_drafts();
                self.finish(command, Some(Reply::CodeDrafts { ids }));
            }
            Command::ReadCodeDraft {
                session_id,
                incarnation_id,
                ..
            } => {
                let draft = self.code_draft(session_id, incarnation_id)?;
                self.finish(command, Some(Reply::CodeDraft { draft }));
            }
            Command::RecoverCodeDraft {
                session_id,
                incarnation_id,
                folder,
                claim,
                discard,
                ..
            } => {
                let recovered = self.recover_code_draft(
                    session_id,
                    incarnation_id,
                    folder,
                    claim.as_deref(),
                    *discard,
                )?;
                self.finish(command, Some(recovered));
            }
            Command::SaveCodeDraft {
                session_id,
                incarnation_id,
                draft,
                ..
            } => {
                self.keep_code_draft(session_id, incarnation_id, draft.as_ref())?;
                self.result(command);
            }
            Command::ReadDraft { place, .. } => {
                let draft = self.unsent(place)?;
                self.finish(command, Some(Reply::Draft { draft }));
            }
            Command::SaveDraft { place, draft, .. } => self.save_draft(place, draft.clone())?,
            Command::AppendDraft { place, text, .. } => self.append_to_draft(place, text)?,
            Command::NotesSend {
                notebook, frame, ..
            } => self.notes_send(*notebook, frame),
            Command::Show { session_id, .. } => {
                if !self.listed(&parse_id(session_id)?) {
                    return Err(Error::NotFound);
                }
                self.emit(EventBody::SessionShow {
                    session_id: session_id.clone(),
                });
                self.result(command);
            }
            Command::ShowProject { project_id, .. } => {
                self.emit(EventBody::ProjectShow {
                    project_id: project_id.clone(),
                });
                self.result(command);
            }
            Command::RetryConnection { .. } => {
                self.network.retry_now();
                self.views.retry_all_now();
                self.dosi.retry_now();
                self.dosi_chat_mut().show_again();
                self.result(command);
            }
            Command::Lifecycle {
                state: AppLifecycle::Background,
                ..
            } => self.go_to_background(command),
            Command::Lifecycle {
                state: AppLifecycle::Foreground,
                ..
            } => {
                if let Some(pausing) = self.pausing.take() {
                    pausing.cancel();
                }
                self.network.resume();
                self.views.retry_all_now();
                self.dosi.retry_now();
                self.result(command);
            }
            Command::NetworkChanged { .. } => {
                self.network.network_changed();
                self.wakes.network_changed();
                self.ask_wakes();
                self.views.retry_all_now();
                self.dosi.retry_now();
                self.result(command);
            }
            command if command.is_dosi() => self.dosi_command(command)?,
            command if command.is_talk() => self.talk_command(command)?,
            Command::MarkProject {
                project_id, unread, ..
            } => {
                if *unread {
                    let looked = self.looked_projects().contains(project_id);
                    self.projects.marks.marking(project_id, looked);
                } else {
                    self.see_project(project_id);
                }
                self.job_capacity()?;
                self.network_command(command.clone());
            }
            Command::ActInProject {
                request_id,
                project_id,
                action:
                    Action::Post {
                        text,
                        drafted: true,
                        ..
                    },
            } => {
                self.job_capacity()?;
                let project_id = project_id.clone();
                let key = self.draft_key(&DraftPlace::Project { project_id })?;
                self.drafts.leave(request_id, key, text.as_str().into());
                self.network_command(command.clone());
            }
            Command::MarkSession {
                session_id, unread, ..
            } => self.mark_session(command, session_id, *unread)?,
            Command::PickFace {
                session_id, face, ..
            } => {
                let entry = self.session_entries().find(|entry| entry.id == *session_id);
                self.faces.pick(
                    self.scope.user.as_deref(),
                    session_id,
                    *face,
                    entry.as_ref(),
                );
                self.publish_catalog();
                self.result(command);
            }
            Command::ArrangeSessions {
                folder_id,
                session_ids,
                ..
            } => {
                let (user, entries) = (self.scope.user.as_deref(), self.entries());
                self.order.arrange(user, folder_id, session_ids, &entries);
                self.publish_catalog();
                self.result(command);
            }
            Command::ArrangeFolders { folder_ids, .. } => {
                let (user, entries) = (self.scope.user.as_deref(), self.entries());
                self.order.arrange_folders(user, folder_ids, &entries);
                self.publish_catalog();
                self.result(command);
            }
            Command::CloseSession { .. } | Command::InterruptSession { .. } => {
                self.end_session(command)?;
            }
            Command::ContinueSession { .. } => self.continue_session(command)?,
            Command::ShowChanges { .. } => self.show_changes(command)?,
            Command::OpenRemote { .. }
            | Command::DisconnectRemote { .. }
            | Command::Shows { .. }
            | Command::Presence { .. } => {
                return Err(Error::Invalid(
                    "remote view commands require a current client".to_owned(),
                ));
            }
            Command::ShareSession { .. }
            | Command::AttachSession { .. }
            | Command::LeaveSession { .. }
            | Command::HideSession { .. } => self.change_membership(command)?,
            Command::Wake { device_id, .. } => {
                self.start_wake(command, device_id, PowerBusy::Waking)?
            }
            Command::TestWake { device_id, .. } => {
                self.start_wake(command, device_id, PowerBusy::Testing)?
            }
            Command::Resize { .. } | Command::Focus { .. } | Command::Blur { .. } => {
                return Err(Error::Invalid(
                    "terminal control requires a current subscription".to_owned(),
                ));
            }
            Command::Login { .. } | Command::Logout { .. } | Command::DeleteAccount { .. } => {
                self.job_capacity()?;
                self.sign_in.begins_change()?;
                self.network_command(command.clone());
            }
            _ => {
                self.job_capacity()?;
                self.network_command(command.clone());
            }
        }
        Ok(())
    }

    fn go_to_background(&mut self, command: &Command) {
        self.drafts.flush();
        self.notes.hurry();
        let pausing = tokio_util::sync::CancellationToken::new();
        if let Some(earlier) = self.pausing.replace(pausing.clone()) {
            earlier.cancel();
        }
        let command = command.clone();
        let stays = pausing.clone();
        let grace = async move {
            tokio::select! {
                () = pausing.cancelled() => {}
                () = tokio::time::sleep(BACKGROUND_GRACE) => {}
            }
        };
        self.spawn(grace, move |runtime, (), _| {
            if stays.is_cancelled() {
                runtime.result(&command);
            } else {
                runtime.pausing = None;
                let paused = runtime.network.pause();
                runtime.spawn(paused, move |runtime, _, _| runtime.result(&command));
            }
        });
    }
}

pub(super) fn run_on_host() -> crate::text::Text {
    text!("Start a program on the computer that hosts this session.")
}
