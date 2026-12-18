use std::{collections::BTreeMap, path::Path};

use super::saver::Saver;

pub(super) struct ProjectSeen {
    accounts: BTreeMap<String, BTreeMap<String, u64>>,
    saver: Saver,
}

impl ProjectSeen {
    pub(super) fn load(data_root: &Path) -> Self {
        let (accounts, saver) = Saver::load(
            data_root.join("network").join("room-seen.json"),
            "which project messages were seen",
        );
        Self { accounts, saver }
    }

    pub(super) fn of(&self, user: Option<&str>) -> Option<&BTreeMap<String, u64>> {
        self.accounts.get(user?)
    }

    pub(super) fn raise(
        &mut self,
        user: &str,
        project: &str,
        position: u64,
        initial_history: Option<u64>,
    ) -> bool {
        let seen = self.accounts.entry(user.to_owned()).or_default();
        let previous = seen.get(project).copied();
        let mark = previous
            .or(initial_history)
            .unwrap_or_default()
            .max(position);
        if previous == Some(mark) {
            return false;
        }
        seen.insert(project.to_owned(), mark);
        self.saver.save_json(&self.accounts);
        true
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}
