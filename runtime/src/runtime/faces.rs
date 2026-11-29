use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use serde::{Deserialize, Serialize};

use super::saver::Saver;
use crate::{
    protocol::{SessionEntry, SessionKind},
    terminal::TerminalFace,
};

const MOST_BYTES: usize = 1024 * 1024;
const MOST_PICKS: usize = 64;

/// The face that a person picked for a terminal on this device. It holds until the terminal's agent
/// reports another face than the one it had at the pick, so a terminal whose agent goes to the chat
/// or waits for its sign-in shows its own face.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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

    /// This device knows the terminals that it restored itself. For another computer's terminal,
    /// the owner and the computer must be those of the pick, so nobody else's terminal takes it.
    fn continued_by(&self, entry: &SessionEntry) -> bool {
        entry.restored_from.as_deref() == Some(&self.id)
            && (entry.kind == SessionKind::Local
                || entry.owner_user_id == self.owner && entry.host_device_id == self.host)
    }
}

/// Keeps the picks of all accounts in memory so saves write the full snapshot without reading disk.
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
            saver: Saver::file(file, "the picked faces of terminals"),
        }
    }

    /// `entry` is the terminal when the list has it. A terminal that just started is not there yet.
    pub(super) fn pick(
        &mut self,
        user: Option<&str>,
        id: &str,
        face: TerminalFace,
        entry: Option<&SessionEntry>,
    ) {
        let picks = self.accounts.entry(account(user)).or_default();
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

    /// Moves the pick of a terminal that restarted to the terminal that continues it, and drops a
    /// pick that its terminal's agent replaced. The pick of a terminal that the list does not have
    /// stays, because its computer can be away.
    pub(super) fn follow(&mut self, user: Option<&str>, entries: &[SessionEntry]) {
        let Some(picks) = self
            .accounts
            .get_mut(&account(user))
            .filter(|picks| !picks.is_empty())
        else {
            return;
        };
        let mut followed = picks
            .iter()
            .filter_map(|pick| {
                let Some(entry) = entries
                    .iter()
                    .find(|entry| pick.of(entry))
                    .or_else(|| entries.iter().find(|entry| pick.continued_by(entry)))
                else {
                    return Some(pick.clone());
                };
                (entry.face.is_none() || entry.face == pick.over).then(|| Pick {
                    id: entry.id.clone(),
                    owner: entry.owner_user_id.clone(),
                    host: entry.host_device_id.clone(),
                    ..pick.clone()
                })
            })
            .collect::<Vec<_>>();
        // A pick that moved to a terminal with a newer pick of its own gives way to that one.
        let mut newest = BTreeSet::new();
        followed.reverse();
        followed.retain(|pick| newest.insert(pick.id.clone()));
        followed.reverse();
        if followed != *picks {
            *picks = followed;
            self.save();
        }
    }

    /// The person's pick while it holds, else where the terminal's agent works.
    pub(super) fn shown(&self, user: Option<&str>, entry: &SessionEntry) -> TerminalFace {
        self.accounts
            .get(&account(user))
            .and_then(|picks| picks.iter().rev().find(|pick| pick.of(entry)))
            .map(|pick| pick.face)
            .or(entry.face)
            .unwrap_or(TerminalFace::Terminal)
    }

    fn save(&self) {
        match serde_json::to_vec(&self.accounts) {
            Ok(bytes) => self.saver.save(bytes),
            Err(error) => tracing::warn!(%error, "could not save the picked faces of terminals"),
        }
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

/// A computer keeps the picks of its terminals also while nobody is signed in.
fn account(user: Option<&str>) -> String {
    user.unwrap_or_default().to_owned()
}

#[cfg(test)]
#[path = "faces_tests.rs"]
mod tests;
