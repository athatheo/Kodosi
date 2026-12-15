use notes::{Answer, Artwork, ArtworkRequest, Reach, ToView};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Completion, Runtime, reachable};
use crate::canvas::{CanvasAnswer, CanvasItem, CanvasKind, CanvasRequest};

const MOST_CHOICES: usize = 24;
const MOST_ARTWORK_BYTES: u64 = 160 * 1024;

struct Choice {
    artwork: Artwork,
    session: Uuid,
    item: CanvasItem,
}

impl Runtime {
    pub(super) fn notes_account(&mut self) {
        let before = self.notes.state();
        let (account, reach) = self.notes_signed();
        self.notes.follow(account, reach, &self.network);
        if self.notes.state() != before {
            self.emit(self.notes_state());
        }
    }

    pub(super) fn notes_orphan(&mut self) {
        let deleted = self
            .network
            .deleted_account()
            .and_then(|account| Uuid::parse_str(&account).ok());
        if self.notes.orphan(deleted) {
            self.emit(self.notes_state());
        }
    }

    fn notes_signed(&self) -> (Option<Uuid>, Reach) {
        let signed = self.network.identity().and_then(|identity| {
            Some((Uuid::parse_str(&identity.user_id).ok()?, identity.enrolled))
        });
        let reach = match signed {
            _ if self.network.needs_update() => Reach::Update,
            Some((_, false)) => Reach::Approval,
            Some(_) if self.online => Reach::Synced,
            Some(_) => Reach::Offline,
            None => self
                .network
                .restoring_event()
                .map_or(Reach::SignIn, |restoring| {
                    if restoring["reason"].is_string() {
                        Reach::Offline
                    } else {
                        // The saved sign-in is still on its way, so nothing holds the writing back yet.
                        Reach::Synced
                    }
                }),
        };
        (signed.map(|(user, _)| user), reach)
    }

    pub(super) fn notes_state(&self) -> Value {
        self.notes.state().map_or_else(
            || json!({"type":"notes.state"}),
            |notebook| json!({"type":"notes.state","notebook":notebook}),
        )
    }

    pub(super) fn notes_send(&self, notebook: u64, frame: &str) {
        self.notes.frame(notebook, frame);
    }

    pub(super) fn notes_changed(&self, notice: &Value) {
        self.notes
            .project_changed(notice.get("sequence").and_then(Value::as_u64));
    }

    pub(super) fn notes_answer(&mut self, answer: Answer) {
        for frame in answer.frames {
            self.emit(json!({"type":"notes.frame","frame":frame}));
        }
        if let Some(request) = answer.artwork {
            self.artwork(request);
        }
    }

    fn gallery(&self) -> Vec<Choice> {
        let dosi = self.dosi_canvases();
        let mut choices = Vec::new();
        for entry in self.session_entries().chain(&dosi) {
            if !entry.is_owner || (!entry.dosi && entry.hidden) || !reachable(entry) {
                continue;
            }
            let (Some(canvas), Ok(session)) = (&entry.canvas, Uuid::parse_str(&entry.id)) else {
                continue;
            };
            if self.canvas_target(session).is_err() {
                continue;
            }
            for item in &canvas.items {
                if item.kind != CanvasKind::Picture
                    || item.missing
                    || !(1..=MOST_ARTWORK_BYTES).contains(&item.bytes)
                {
                    continue;
                }
                let revision = format!(
                    "{session}:{}:{}:{}",
                    entry.incarnation_id, item.revision, item.key
                );
                choices.push(Choice {
                    artwork: Artwork {
                        id: crate::hex::sha256_hex(revision.as_bytes()),
                        name: item.name.clone(),
                        source: entry.name.clone(),
                    },
                    session,
                    item: item.clone(),
                });
            }
        }
        choices.sort_by_key(|choice| std::cmp::Reverse(choice.item.changed));
        choices.truncate(MOST_CHOICES);
        choices
    }

    fn artwork(&mut self, request: ArtworkRequest) {
        let choices = self.gallery();
        let Some(id) = &request.id else {
            self.notes_reply(&ToView::Gallery {
                to: request.view,
                request: request.request,
                items: choices.into_iter().map(|choice| choice.artwork).collect(),
            });
            return;
        };
        // Never turn a name from a note into a file read. Only the exact revision
        // still offered by the person's own canvas can cross into Notes.
        let Some(notebook) = self.notes.state() else {
            return;
        };
        let Some(choice) = choices.into_iter().find(|choice| choice.artwork.id == *id) else {
            return self.artwork_answer(request, None);
        };
        let Ok(target) = self.canvas_target(choice.session) else {
            return self.artwork_answer(request, None);
        };
        if self.job_capacity().is_err() {
            return self.artwork_answer(request, None);
        }
        let item = choice.item;
        let read = target.canvas(CanvasRequest::Read {
            key: item.key.clone(),
            revision: item.revision,
            offset: 0,
        });
        self.spawn(async move {
            let data = match read.await {
                Ok(CanvasAnswer::Part {
                    kind: CanvasKind::Picture,
                    key,
                    revision,
                    offset: 0,
                    total,
                    data,
                    ..
                }) if key == item.key
                    && revision == item.revision
                    && total == item.bytes
                    && data.len() as u64 == total.div_ceil(3) * 4 =>
                {
                    Some(data)
                }
                _ => None,
            };
            Completion::NoteArtwork {
                notebook,
                request,
                data,
            }
        });
    }

    pub(super) fn artwork_answer(&self, request: ArtworkRequest, data: Option<String>) {
        let data = data.filter(|_| {
            self.gallery()
                .iter()
                .any(|choice| Some(&choice.artwork.id) == request.id.as_ref())
        });
        self.notes_reply(&ToView::Artwork {
            to: request.view,
            request: request.request,
            data,
        });
    }

    fn notes_reply(&self, reply: &ToView) {
        if let Ok(frame) = serde_json::to_string(reply) {
            self.emit(json!({"type":"notes.frame","frame":frame}));
        }
    }
}
