use serde_json::{Value, json};

use super::Runtime;

impl Runtime {
    pub(super) fn notes_account(&mut self) {
        let user = self.approved_account().map(|(user, _)| user);
        if self.notes.account(user, &self.network)
            && let Some(listed) = self.cached_events.get("projects.snapshot")
        {
            self.suggest_projects(listed);
        }
    }

    pub(super) fn notes_send(&self, frame: &str) {
        self.notes_frames(self.notes.frame(frame));
    }

    pub(super) fn notes_changed(&self, notice: &Value) {
        self.notes
            .project_changed(notice.get("sequence").and_then(Value::as_u64));
    }

    /// Gives the views the names of the person's projects to suggest for a new page.
    pub(super) fn suggest_projects(&self, listed: &Value) {
        let names = listed["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|project| project["name"].as_str().map(str::to_owned))
            .collect();
        self.notes_frames(self.notes.suggest(names));
    }

    pub(super) fn notes_frames(&self, frames: Vec<String>) {
        for frame in frames {
            self.emit(json!({"type":"notes.frame","frame":frame}));
        }
    }
}
