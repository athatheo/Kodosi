use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use serde::{Deserialize, Serialize};

use super::{account, saver::Saver};
use crate::protocol::{SessionEntry, SessionKind};

const MOST_BYTES: usize = 1024 * 1024;
const MOST_PLACES: usize = 128;

/// The list of the sidebar that a session is in: its folder, and for another computer's session
/// also its owner and that computer. A session of this computer gets its owner and computer only
/// once the service lists it, so they do not name its list.
type List<'a> = [Option<&'a str>; 3];

fn list_of(entry: &SessionEntry) -> List<'_> {
    let remote = entry.kind != SessionKind::Local;
    [
        entry.working_dir.as_deref(),
        entry.owner_user_id.as_deref().filter(|_| remote),
        entry.host_device_id.as_deref().filter(|_| remote),
    ]
}

/// A session that the person put in its place in its list. Its computer lets the place move to the
/// session that continues it after a restart.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Place {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
}

impl Place {
    fn of(entry: &SessionEntry) -> Self {
        let [folder, owner, host] = list_of(entry).map(|part| part.map(str::to_owned));
        Self {
            id: entry.id.clone(),
            owner,
            host,
            folder,
        }
    }

    fn list(&self) -> List<'_> {
        [
            self.folder.as_deref(),
            self.owner.as_deref(),
            self.host.as_deref(),
        ]
    }
}

/// The order that the person put sessions in on this device, for each account. The sessions of a
/// list that the person arranged stay together in their order, and the newest arrangement comes
/// last.
pub(super) struct Order {
    accounts: BTreeMap<String, Vec<Place>>,
    saver: Saver,
}

impl Order {
    pub(super) fn load(data_root: &Path) -> Self {
        let file = data_root.join("network").join("session-order.json");
        let accounts = std::fs::read(&file)
            .ok()
            .filter(|bytes| bytes.len() <= MOST_BYTES)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            accounts,
            saver: Saver::file(file, "the order of sessions"),
        }
    }

    /// The person put the sessions of a list in this order: the list that most of them are in, and
    /// of those the one that they leave the fewest sessions out of. A session that went to another
    /// list since the app showed it keeps its place there. The other sessions of the list lose their
    /// places, so each that comes back to the list comes last, as a new one does. When there are
    /// too many places, those of sessions that the list does not have go first, so the lists that
    /// are there keep their order.
    pub(super) fn arrange(&mut self, user: Option<&str>, ids: &[String], entries: &[SessionEntry]) {
        let mut seen = HashSet::new();
        let mut arranged = ids
            .iter()
            .filter(|id| seen.insert(id.as_str()))
            .filter_map(|id| entries.iter().find(|entry| entry.id == *id).map(Place::of))
            .collect::<Vec<_>>();
        let Some(list) = arranged
            .iter()
            .min_by_key(|place| {
                let list = place.list();
                let members = arranged.iter().filter(|other| other.list() == list);
                let left_out = entries
                    .iter()
                    .filter(|entry| list_of(entry) == list && !seen.contains(entry.id.as_str()));
                (Reverse(members.count()), left_out.count())
            })
            .cloned()
        else {
            return;
        };
        arranged.retain(|place| place.list() == list.list());
        let places = self.accounts.entry(account(user).to_owned()).or_default();
        places.retain(|place| {
            place.list() != list.list() && !arranged.iter().any(|ours| ours.id == place.id)
        });
        places.extend(arranged);
        if places.len() > MOST_PLACES {
            let listed = entries
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<HashSet<_>>();
            while places.len() > MOST_PLACES {
                let oldest = places
                    .iter()
                    .position(|place| !listed.contains(place.id.as_str()))
                    .unwrap_or(0);
                places.remove(oldest);
            }
        }
        self.save();
    }

    /// Moves the place of a session that restarted to the session that continues it, and says
    /// whether a place moved. The place of a session that the list does not have stays, because
    /// its computer can be away.
    pub(super) fn follow(&mut self, user: Option<&str>, entries: &[SessionEntry]) -> bool {
        let Some(places) = self.accounts.get_mut(account(user)) else {
            return false;
        };
        let restored = entries
            .iter()
            .filter(|entry| entry.restored_from.is_some())
            .collect::<Vec<_>>();
        let mut moved = false;
        for place in places.iter_mut() {
            if let Some(entry) = restored.iter().find(|entry| {
                super::continues(
                    entry,
                    &place.id,
                    place.owner.as_deref(),
                    place.host.as_deref(),
                )
            }) && !entries.iter().any(|listed| listed.id == place.id)
            {
                *place = Place {
                    folder: place.folder.take(),
                    ..Place::of(entry)
                };
                moved = true;
            }
        }
        if moved {
            super::keep_newest(places, |place| place.id.as_str());
            self.save();
        }
        moved
    }

    /// Puts the sessions of each list in the order that the person gave them, in the places that
    /// the sessions of that list take, as long as each is in the folder where it got its place.
    /// The other sessions of the list come after them in their order, and the sessions of other
    /// lists keep their places.
    pub(super) fn sort(&self, user: Option<&str>, entries: &mut Vec<SessionEntry>) {
        let Some(places) = self
            .accounts
            .get(account(user))
            .filter(|places| !places.is_empty())
        else {
            return;
        };
        let ranks: HashMap<&str, (usize, Option<&str>)> = places
            .iter()
            .enumerate()
            .map(|(rank, place)| (place.id.as_str(), (rank, place.folder.as_deref())))
            .collect();
        let rank = |entry: &SessionEntry| {
            ranks
                .get(entry.id.as_str())
                .filter(|(_, folder)| *folder == entry.working_dir.as_deref())
                .map_or(usize::MAX, |(rank, _)| *rank)
        };
        let mut lists = HashMap::<List<'_>, Vec<usize>>::new();
        for (at, entry) in entries.iter().enumerate() {
            lists.entry(list_of(entry)).or_default().push(at);
        }
        let mut order = (0..entries.len()).collect::<Vec<_>>();
        for slots in lists.into_values() {
            let mut members = slots.clone();
            members.sort_by_cached_key(|at| (rank(&entries[*at]), *at));
            for (slot, member) in slots.into_iter().zip(members) {
                order[slot] = member;
            }
        }
        let mut taken = std::mem::take(entries)
            .into_iter()
            .map(Some)
            .collect::<Vec<_>>();
        entries.extend(order.into_iter().filter_map(|at| taken[at].take()));
    }

    /// Leaves out the oldest places until the order fits the file that a restart reads.
    fn save(&mut self) {
        loop {
            match serde_json::to_vec(&self.accounts) {
                Ok(bytes) if bytes.len() <= MOST_BYTES => return self.saver.save(bytes),
                Ok(_) => {
                    let Some(places) = self
                        .accounts
                        .values_mut()
                        .max_by_key(|places| places.len())
                        .filter(|places| !places.is_empty())
                    else {
                        return;
                    };
                    places.remove(0);
                }
                Err(error) => {
                    return tracing::warn!(%error, "could not save the order of sessions");
                }
            }
        }
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod tests;
