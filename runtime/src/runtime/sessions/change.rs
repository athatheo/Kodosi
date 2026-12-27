//! What a session reports about itself.

use super::{entry::newcomer, views::View};
use crate::runtime::Runtime;
use crate::{
    EventBody,
    network::Carried,
    terminal::{SessionChange, Told},
};
use uuid::Uuid;

impl Runtime {
    pub(in crate::runtime) fn change(&mut self, change: SessionChange) {
        match change {
            #[cfg(feature = "host")]
            SessionChange::Here { id, said } => self.terminal_said(id, said),
            #[cfg(feature = "host")]
            SessionChange::Prepared(id) => self.faces.prepared(&id.to_string()),
            SessionChange::There { id, instance, told } => {
                let view = self.views.get(id).and_then(View::instance);
                if view == Some(instance) {
                    self.remote_told(id, told);
                }
            }
            SessionChange::PipeEnded {
                pipe,
                attempt,
                carried,
            } => self.pipes.ended(pipe, attempt, carried),
            SessionChange::ChatSent { pipe, id, refusal } => {
                self.message_answered(pipe, &id, refusal);
            }
            SessionChange::ChatPicture {
                pipe,
                attempt,
                part,
            } => self.picture_arrived(pipe, attempt, part),
            SessionChange::ChatNamed { pipe, key, reply } => {
                drop(reply.send(self.unsent_message(pipe, &key)));
            }
        }
    }

    fn remote_told(&mut self, id: Uuid, told: Told) {
        match told {
            Told::Metadata(record) => {
                let looked_on = self.view_heard(id);
                if let Some(remote) = self.remotes.get_mut(id)
                    && remote.record != record
                {
                    if record.only_title_differs(&mut remote.record) {
                        return self.catalog.changes_soon(tokio::time::Instant::now());
                    }
                    let (before, now) = (&remote.record.connected_users, &record.connected_users);
                    if looked_on
                        && let joined @ Some(_) = newcomer(before, now, self.scope.user.as_deref())
                    {
                        remote.joined = joined;
                    }
                    remote.record = record;
                    self.follow_window(id);
                    self.publish_catalog();
                }
            }
            Told::Stalled(stalled) => self.view_told(id, |view| view.set_late(stalled)),
            Told::Direct(direct) => self.view_told(id, |view| view.direct = direct),
            Told::File {
                name,
                state,
                sent,
                total,
                message,
            } => self.emit(EventBody::SessionFile {
                session_id: id.to_string(),
                name,
                state,
                sent,
                total,
                message,
            }),
            Told::Paused => self.remote_paused(id),
            Told::Wanted => self.remote_wanted(id),
            Told::Resumed => self.remote_resumed(id),
            Told::WordsLost(carried) => {
                if self.note_input_failure(id, carried == Carried::Unknown) {
                    self.publish_catalog();
                }
            }
            Told::Interrupted(loss) => self.remote_lost(id, loss, true),
            Told::Closed(loss) => self.remote_lost(id, loss, false),
            Told::Ended => {
                self.forget_view(id);
                self.remotes.forget(id);
                self.publish_catalog();
            }
        }
    }
}
