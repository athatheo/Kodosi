//! Whether a session shows its chat or its terminal, for this person on this device.

use std::{collections::BTreeMap, path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::{
    agents::SessionFace,
    protocol::{ConnectionState, SessionEntry, SessionStatus},
    saver::Saver,
    terminal::ProgramState,
};

const MOST_PICKS: usize = 64;

#[derive(Serialize, Deserialize)]
struct Pick {
    id: String,
    face: SessionFace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    over: Option<SessionFace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<String>,
}

impl Pick {
    fn of(&self, entry: &SessionEntry) -> bool {
        entry.id == self.id
    }

    fn continued_by(&self, entry: &SessionEntry) -> bool {
        super::entry::continues(entry, &self.id, self.owner.as_deref(), self.host.as_deref())
    }
}

pub(in crate::runtime) struct Faces {
    accounts: BTreeMap<String, Vec<Pick>>,
    transitions: BTreeMap<String, Transition>,
    saver: Saver,
}

/// What a session shows while it starts or closes.
struct Transition {
    until: Option<Instant>,
    face: SessionFace,
    closing: bool,
}

impl Faces {
    pub(in crate::runtime) fn load(data_root: &Path) -> Self {
        let (accounts, saver) = Saver::load(
            data_root.join("network").join("terminal-faces.json"),
            "the picked faces of sessions",
        );
        Self {
            accounts,
            transitions: BTreeMap::new(),
            saver,
        }
    }

    pub(in crate::runtime) fn prepare_chat(&mut self, id: &str) {
        self.transitions.insert(
            id.to_owned(),
            Transition {
                until: None,
                face: SessionFace::Chat,
                closing: false,
            },
        );
    }

    /// Give the chat time to connect once the command can run. A provider that cannot
    /// open its chat may need an answer in the terminal.
    pub(in crate::runtime) fn prepared(&mut self, id: &str) {
        if let Some(step) = self.transitions.get_mut(id)
            && !step.closing
        {
            step.until = Some(Instant::now() + Duration::from_secs(8));
        }
    }

    pub(in crate::runtime) fn close(&mut self, id: &str, face: SessionFace) {
        self.transitions.insert(
            id.to_owned(),
            Transition {
                until: Some(Instant::now() + Duration::from_secs(10)),
                face,
                closing: true,
            },
        );
    }

    pub(in crate::runtime) fn finish(&mut self, id: &str) -> bool {
        self.transitions.remove(id).is_some()
    }

    pub(in crate::runtime) fn forget_transitions(&mut self) {
        self.transitions.clear();
    }

    pub(in crate::runtime) fn due(&self) -> Option<Instant> {
        self.transitions
            .values()
            .filter_map(|step| step.until)
            .min()
    }

    pub(in crate::runtime) fn expire(&mut self, now: Instant) -> bool {
        let before = self.transitions.len();
        self.transitions
            .retain(|_, step| step.until.is_none_or(|until| until > now));
        before != self.transitions.len()
    }

    pub(in crate::runtime) fn pick(
        &mut self,
        user: Option<&str>,
        id: &str,
        face: SessionFace,
        entry: Option<&SessionEntry>,
    ) {
        let starting = self.transitions.get(id).is_some_and(|step| !step.closing);
        if starting {
            self.finish(id);
        }
        let picks = self
            .accounts
            .entry(user.unwrap_or_default().to_owned())
            .or_default();
        picks.retain(|pick| pick.id != id);
        picks.push(Pick {
            id: id.to_owned(),
            face,
            over: entry
                .and_then(|entry| entry.face)
                .or(starting.then_some(SessionFace::Chat)),
            owner: entry.and_then(|entry| entry.owner_user_id.clone()),
            host: entry.and_then(|entry| entry.host_device_id.clone()),
        });
        let extra = picks.len().saturating_sub(MOST_PICKS);
        picks.drain(..extra);
        self.saver.save_json(&self.accounts);
    }

    pub(in crate::runtime) fn follow(&mut self, user: Option<&str>, entries: &[SessionEntry]) {
        if !self.transitions.is_empty() {
            for entry in entries {
                if self
                    .transitions
                    .get(&entry.id)
                    .is_some_and(|step| !step.closing)
                    && (entry.face.is_some()
                        || entry.program_outside
                        || entry.program_note.is_some()
                        || entry.program_status.as_ref().is_some_and(|status| {
                            matches!(status.state, ProgramState::Blocked | ProgramState::Error)
                        }))
                {
                    self.finish(&entry.id);
                }
            }
        }
        let Some(picks) = self
            .accounts
            .get_mut(user.unwrap_or_default())
            .filter(|picks| !picks.is_empty())
        else {
            return;
        };
        let mut changed = false;
        picks.retain_mut(|pick| {
            let Some(entry) = entries
                .iter()
                .find(|entry| pick.of(entry))
                .or_else(|| entries.iter().find(|entry| pick.continued_by(entry)))
            else {
                return true;
            };
            if entry.face.is_some() && entry.face != pick.over {
                changed = true;
                return false;
            }
            if entry.id != pick.id
                || entry.owner_user_id != pick.owner
                || entry.host_device_id != pick.host
            {
                pick.id.clone_from(&entry.id);
                pick.owner.clone_from(&entry.owner_user_id);
                pick.host.clone_from(&entry.host_device_id);
                changed = true;
            }
            true
        });
        if changed {
            super::order::keep_newest(picks, |pick| pick.id.as_str());
            self.saver.save_json(&self.accounts);
        }
    }

    pub(in crate::runtime) fn shown(
        &self,
        user: Option<&str>,
        entry: &SessionEntry,
    ) -> SessionFace {
        if let Some(step) = self.transitions.get(&entry.id) {
            return step.face;
        }
        if entry.face.is_none()
            && (entry.program.is_some() || entry.program_note.is_some())
            && entry.status == SessionStatus::Running
            && matches!(
                entry.connection_state,
                ConnectionState::Local | ConnectionState::Connected
            )
        {
            return SessionFace::Terminal;
        }
        self.accounts
            .get(user.unwrap_or_default())
            .and_then(|picks| picks.iter().rev().find(|pick| pick.of(entry)))
            .map(|pick| pick.face)
            .or(entry.face)
            .unwrap_or(SessionFace::Terminal)
    }

    pub(in crate::runtime) fn present(&self, user: Option<&str>, entry: &mut SessionEntry) {
        entry.shown_face = self.shown(user, entry);
        entry.starting_chat = false;
        if let Some(step) = self.transitions.get(&entry.id) {
            if step.closing {
                entry.status = SessionStatus::Closing;
            } else {
                entry.starting_chat = true;
            }
        }
    }

    pub(in crate::runtime) async fn saved(&self) {
        self.saver.saved().await;
    }
}
