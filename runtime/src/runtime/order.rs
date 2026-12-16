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

type List<'a> = [Option<&'a str>; 3];

fn group_dir(entry: &SessionEntry) -> Option<&str> {
    entry
        .repository_dir
        .as_deref()
        .or(entry.working_dir.as_deref())
}

fn list_of(entry: &SessionEntry) -> List<'_> {
    let remote = entry.kind != SessionKind::Local;
    [
        group_dir(entry),
        entry.owner_user_id.as_deref().filter(|_| remote),
        entry.host_device_id.as_deref().filter(|_| remote),
    ]
}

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

    pub(super) fn arrange(&mut self, user: Option<&str>, ids: &[String], entries: &[SessionEntry]) {
        let mut seen = HashSet::new();
        let arranged = ids
            .iter()
            .filter(|id| seen.insert(id.as_str()))
            .filter_map(|id| entries.iter().find(|entry| entry.id == *id))
            .collect::<Vec<_>>();
        let Some(list) = arranged
            .iter()
            .map(|entry| list_of(entry))
            .min_by_key(|list| {
                let members = arranged.iter().filter(|other| list_of(other) == *list);
                let left_out = entries
                    .iter()
                    .filter(|entry| list_of(entry) == *list && !seen.contains(entry.id.as_str()));
                (Reverse(members.count()), left_out.count())
            })
        else {
            return;
        };
        let moved = arranged.into_iter().filter(|entry| list_of(entry) == list);
        let mut ordered = entries
            .iter()
            .filter(|entry| list_of(entry) == list)
            .collect::<Vec<_>>();
        let slots = ordered
            .iter_mut()
            .filter(|entry| seen.contains(entry.id.as_str()));
        for (slot, entry) in slots.zip(moved) {
            *slot = entry;
        }
        let places = self.accounts.entry(account(user).to_owned()).or_default();
        places.retain(|place| {
            place.list() != list && !ordered.iter().any(|entry| entry.id == place.id)
        });
        places.extend(ordered.into_iter().map(Place::of));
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

    pub(super) fn sort(&self, user: Option<&str>, entries: &mut [SessionEntry]) {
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
                .filter(|(_, folder)| *folder == group_dir(entry))
                .map_or(usize::MAX, |(rank, _)| *rank)
        };
        let mut lists = HashMap::<List<'_>, Vec<usize>>::new();
        for (at, entry) in entries.iter().enumerate() {
            lists.entry(list_of(entry)).or_default().push(at);
        }
        let mut destination = (0..entries.len()).collect::<Vec<_>>();
        for slots in lists.into_values().filter(|slots| slots.len() > 1) {
            let mut members = slots.clone();
            members.sort_by_cached_key(|at| rank(&entries[*at]));
            for (member, slot) in members.into_iter().zip(slots) {
                destination[member] = slot;
            }
        }
        for at in 0..entries.len() {
            while destination[at] != at {
                let to = destination[at];
                entries.swap(at, to);
                destination.swap(at, to);
            }
        }
    }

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
