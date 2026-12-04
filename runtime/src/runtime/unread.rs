use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use tokio::time::Instant;

const ASK_AGAIN: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct UnreadMarks {
    marked: BTreeSet<String>,
    held: BTreeSet<String>,
    asked: HashMap<String, Instant>,
}

impl UnreadMarks {
    pub(super) fn contains(&self, id: &str) -> bool {
        self.marked.contains(id)
    }

    pub(super) fn listed(&mut self, marked: BTreeSet<String>, looked: &BTreeSet<String>) {
        self.held.extend(
            marked
                .difference(&self.marked)
                .filter(|id| looked.contains(*id))
                .cloned(),
        );
        self.marked = marked;
        self.held.retain(|id| self.marked.contains(id));
        self.asked.retain(|id, _| self.marked.contains(id));
    }

    pub(super) fn marking(&mut self, id: &str, looked: bool) {
        self.asked.remove(id);
        if looked {
            self.held.insert(id.to_owned());
        }
    }

    pub(super) fn taken_back(&mut self, id: &str) -> bool {
        self.asked.remove(id);
        self.held.remove(id);
        self.marked.remove(id)
    }

    pub(super) fn look(&mut self, looked: &BTreeSet<String>, now: Instant) -> Vec<String> {
        self.held.retain(|id| looked.contains(id));
        let due = self
            .marked
            .intersection(looked)
            .filter(|id| !self.held.contains(*id))
            .filter(|id| {
                self.asked
                    .get(*id)
                    .is_none_or(|asked| now.saturating_duration_since(*asked) >= ASK_AGAIN)
            })
            .cloned()
            .collect::<Vec<_>>();
        for id in &due {
            self.asked.insert(id.clone(), now);
        }
        due
    }

    pub(super) fn due(&self, looked: &BTreeSet<String>) -> Option<Instant> {
        self.asked
            .iter()
            .filter(|(id, _)| looked.contains(*id) && !self.held.contains(*id))
            .map(|(_, asked)| *asked + ASK_AGAIN)
            .min()
    }
}
