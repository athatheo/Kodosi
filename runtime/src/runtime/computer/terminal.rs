//! What the terminals here say, and how the rest of the runtime reaches them.

use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    sync::Arc,
};

use uuid::Uuid;

use super::{Here, MAX_SESSIONS, Runtime, target::Target};
use crate::{
    EventBody,
    canvas::{CanvasAnswer, CanvasHandle, CanvasRequest},
    chat::ChatHandle,
    files::SentFile,
    network::TerminalStatus,
    pipe::PipeEnds,
    protocol::{SessionDetail, SessionEntry, SessionKind},
    terminal::{Answer, Board, ProgramState, Said, TerminalMetadata},
};

impl Here {
    pub(super) fn note_details(&self, details: &[SessionDetail]) -> u64 {
        let mut hasher = DefaultHasher::new();
        details.hash(&mut hasher);
        let version = hasher.finish();
        self.details
            .send_if_modified(|current| current.replace(version) != Some(version));
        version
    }

    pub(in crate::runtime) fn target(&self, id: Uuid) -> Option<Target> {
        let local = self.local.get(&id)?;
        Some(Arc::new(local.terminal.clone()))
    }
}

impl Runtime {
    /// Takes over what a terminal here says about itself, and does what follows from it.
    pub(in crate::runtime) fn hear_terminal(&mut self, id: Uuid) {
        if self.sync_dosi_canvas(id) {
            return;
        }
        let look = self.here.look.now();
        let Some(local) = self.here.local.get_mut(&id) else {
            return;
        };
        let Some(mut before) = local.hear(look, self.scope.user.as_deref()) else {
            return;
        };
        if local.record.only_title_differs(&mut before) {
            return self.catalog.changes_soon(tokio::time::Instant::now());
        }
        let other_program = local.record.program != before.program;
        if other_program {
            local.program_changed(&self.here.launcher);
            self.here.agent_changes.forget(id);
        }
        let works = |record: &TerminalMetadata| {
            let status = record.status.as_ref();
            status.is_some_and(|status| status.state == ProgramState::Working)
        };
        let other_status = local.record.status != before.status;
        if other_status && local.record.status.is_some() && local.agent().is_some() {
            local.conversation.came_up();
        }
        let ended_turn = works(&before) && !works(&local.record);
        self.publish_catalog();
        if other_program {
            self.find_account(id);
        }
        if other_status {
            self.tell_mentions();
            self.type_agent_changes();
            self.continue_restored();
        }
        if ended_turn {
            self.count_branch(id);
        }
    }

    /// Does what follows from the words of a terminal here.
    pub(in crate::runtime) fn terminal_said(&mut self, id: Uuid, said: Said) {
        let key = id.to_string();
        let unwatched = |runtime: &Self| !runtime.watched().contains(&key);
        match said {
            Said::News => self.hear_terminal(id),
            Said::Agent(change) => {
                if let Err(error) = self.change_agent_here(id, &change) {
                    tracing::debug!(%id, error = %error.text(), "a change of the agent stays undone");
                }
            }
            Said::Bell => {
                self.emit(EventBody::TerminalBell {
                    session_id: key.clone(),
                });
                if self.here.hosts(&id) && !self.attention.signed(&key) && unwatched(self) {
                    self.attention.mark_here(&key);
                    self.publish_catalog();
                }
            }
            Said::Seen => {
                if self.attention.seen_elsewhere(&key) {
                    self.publish_catalog();
                }
            }
            Said::ShowChanges => self.show_changes_here(id),
            Said::Notification { title, body } => {
                let Some(local) = self.here.local.get(&id) else {
                    return;
                };
                let incarnation = local.terminal.incarnation_id;
                if self.attention.marked(&key) || !unwatched(self) {
                    return;
                }
                self.attention.mark_here(&key);
                self.publish_catalog();
                if let Some(cue) = self.attention.notification_cue(tokio::time::Instant::now()) {
                    self.emit(EventBody::TerminalNotification {
                        session_id: key,
                        runtime_incarnation_id: incarnation.to_string(),
                        title,
                        body,
                        cue,
                    });
                }
            }
            Said::Ended(reason) => {
                self.ended(id);
                tracing::info!(%id, %reason, "session ended");
            }
        }
    }

    pub(super) fn share_statuses(&self) {
        for (id, local) in &self.here.local {
            let status = TerminalStatus::of(&local.terminal.record.borrow())
                .marked(self.attention.marked_state(&id.to_string()));
            local.shared.send_if_modified(|shared| {
                let new = *shared != status;
                *shared = status;
                new
            });
        }
    }

    pub(in crate::runtime) fn board_here(&self, id: Uuid) -> Option<Arc<dyn Board>> {
        let (canvas, chat) = if let Some(canvas) = self.here.dosi_canvas.canvas_of(id) {
            (canvas, None)
        } else {
            let terminal = &self.here.local.get(&id)?.terminal;
            (&terminal.canvas, Some(terminal.chat.clone()))
        };
        Some(Arc::new(OwnBoard {
            canvas: canvas.clone(),
            chat,
            person: self.scope.user.clone(),
        }))
    }
}

/// What the other devices of this person may ask about the sessions here, always in the same order.
pub(super) fn details(entries: &[SessionEntry]) -> Vec<SessionDetail> {
    let here = entries
        .iter()
        .filter(|entry| entry.kind == SessionKind::Local);
    let mut details = here.map(SessionDetail::of).collect::<Vec<_>>();
    details.sort_by(|left, right| left.session_id.cmp(&right.session_id));
    details.truncate(MAX_SESSIONS);
    details
}

/// The canvas of a session here, and its chat.
struct OwnBoard {
    canvas: CanvasHandle,
    chat: Option<ChatHandle>,
    person: Option<String>,
}

impl Board for OwnBoard {
    fn attach(&self, file: SentFile, page: bool) -> Answer<String> {
        let canvas = self.canvas.clone();
        Box::pin(async move { Ok(canvas.attach(file, page).await?) })
    }

    fn ask(&self, request: CanvasRequest) -> Answer<CanvasAnswer> {
        let canvas = self.canvas.clone();
        Box::pin(async move { Ok(canvas.request(request).await?) })
    }

    fn open(&self, _pipe: Uuid, view: Uuid, key: String, name: String) -> Answer<PipeEnds> {
        let (canvas, chat) = (self.canvas.clone(), self.chat.clone());
        let view = view.to_string();
        let person = self.person.clone().unwrap_or_else(|| view.clone());
        Box::pin(async move {
            if let Some(chat) = chat.filter(|_| key == crate::pipe::CHAT_PIPE) {
                return Ok(chat.attach(None).await?);
            }
            let owner = Some(crate::desktop::Viewer::Local);
            Ok(canvas.document(&key, view, person, name, owner).await?)
        })
    }
}
