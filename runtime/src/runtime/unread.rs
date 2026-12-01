use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use tokio::time::Instant;

/// Lets a take-back that the server did not get go out again.
const ASK_AGAIN: Duration = Duration::from_secs(10);

/// The sessions or project chats that the person marked unread on any of their devices,
/// as the server lists them. A look of this device takes a mark back, except a look that went on
/// when the mark came, so that what the person marks while they look at it stays unread.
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

    /// The person marks `id` again on this device: an earlier take-back no longer counts, and the
    /// look that goes on holds the mark even when the next listing has it already.
    pub(super) fn marking(&mut self, id: &str, looked: bool) {
        self.asked.remove(id);
        if looked {
            self.held.insert(id.to_owned());
        }
    }

    /// The server took the mark back. A later listing that has it again brings a new mark, which
    /// a look that goes on then holds.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn a_look_takes_a_mark_back_once_but_not_the_look_that_went_on_when_it_came() {
        let start = Instant::now();
        let mut marks = UnreadMarks::default();
        marks.listed(ids(&["shown", "away"]), &ids(&["shown"]));
        assert!(marks.contains("shown") && marks.contains("away"));
        assert_eq!(marks.look(&ids(&["shown"]), start), Vec::<String>::new());
        assert_eq!(marks.look(&ids(&[]), start), Vec::<String>::new());
        assert_eq!(
            marks.look(&ids(&["shown", "away"]), start),
            ["away", "shown"]
        );
        assert_eq!(
            marks.look(&ids(&["shown", "away"]), start),
            Vec::<String>::new()
        );
        assert_eq!(marks.due(&ids(&["away"])), Some(start + ASK_AGAIN));
        assert_eq!(
            marks.look(&ids(&["away"]), start + ASK_AGAIN),
            ["away"],
            "a take-back that the server did not get goes out again"
        );
        marks.listed(ids(&["shown"]), &ids(&[]));
        assert!(!marks.contains("away"));
    }

    #[test]
    fn what_the_person_marks_while_they_look_at_it_stays_until_they_look_again() {
        let start = Instant::now();
        let mut marks = UnreadMarks::default();
        marks.listed(ids(&["session"]), &ids(&[]));
        assert_eq!(marks.look(&ids(&["session"]), start), ["session"]);
        marks.marking("session", true);
        marks.listed(ids(&["session"]), &ids(&["session"]));
        assert_eq!(marks.look(&ids(&["session"]), start), Vec::<String>::new());
        assert_eq!(marks.due(&ids(&["session"])), None);
        assert_eq!(marks.look(&ids(&[]), start), Vec::<String>::new());
        assert_eq!(marks.look(&ids(&["session"]), start), ["session"]);

        assert!(marks.taken_back("session"));
        marks.listed(ids(&["session"]), &ids(&["session"]));
        assert_eq!(
            marks.look(&ids(&["session"]), start),
            Vec::<String>::new(),
            "a mark that another device sets again after the take-back is new to this look"
        );
    }
}
