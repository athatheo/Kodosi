use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};

use super::{account, saver::Saver};
use crate::{protocol::SessionEntry, terminal::TerminalFace};

const MOST_BYTES: usize = 1024 * 1024;
const MOST_PICKS: usize = 64;

#[derive(Serialize, Deserialize)]
struct Pick {
    id: String,
    face: TerminalFace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    over: Option<TerminalFace>,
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
        super::continues(entry, &self.id, self.owner.as_deref(), self.host.as_deref())
    }
}

pub(super) struct Faces {
    accounts: BTreeMap<String, Vec<Pick>>,
    saver: Saver,
}

impl Faces {
    pub(super) fn load(data_root: &Path) -> Self {
        let file = data_root.join("network").join("terminal-faces.json");
        let accounts = std::fs::read(&file)
            .ok()
            .filter(|bytes| bytes.len() <= MOST_BYTES)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            accounts,
            saver: Saver::file(file, "the picked faces of sessions"),
        }
    }

    pub(super) fn pick(
        &mut self,
        user: Option<&str>,
        id: &str,
        face: TerminalFace,
        entry: Option<&SessionEntry>,
    ) {
        let picks = self.accounts.entry(account(user).to_owned()).or_default();
        picks.retain(|pick| pick.id != id);
        picks.push(Pick {
            id: id.to_owned(),
            face,
            over: entry.and_then(|entry| entry.face),
            owner: entry.and_then(|entry| entry.owner_user_id.clone()),
            host: entry.and_then(|entry| entry.host_device_id.clone()),
        });
        let extra = picks.len().saturating_sub(MOST_PICKS);
        picks.drain(..extra);
        self.save();
    }

    pub(super) fn follow(&mut self, user: Option<&str>, entries: &[SessionEntry]) {
        let Some(picks) = self
            .accounts
            .get_mut(account(user))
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
            super::keep_newest(picks, |pick| pick.id.as_str());
            self.save();
        }
    }

    pub(super) fn shown(&self, user: Option<&str>, entry: &SessionEntry) -> TerminalFace {
        self.accounts
            .get(account(user))
            .and_then(|picks| picks.iter().rev().find(|pick| pick.of(entry)))
            .map(|pick| pick.face)
            .or(entry.face)
            .unwrap_or(TerminalFace::Terminal)
    }

    fn save(&self) {
        match serde_json::to_vec(&self.accounts) {
            Ok(bytes) => self.saver.save(bytes),
            Err(error) => tracing::warn!(%error, "could not save the picked faces of sessions"),
        }
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

#[cfg(test)]
#[path = "faces_tests.rs"]
mod tests;
