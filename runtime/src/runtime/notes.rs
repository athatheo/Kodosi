use notes::Reach;
use serde_json::{Value, json};
use uuid::Uuid;

use super::Runtime;

impl Runtime {
    pub(super) fn notes_account(&mut self) {
        let before = self.notes.state();
        let (account, reach) = self.notes_signed();
        if self.notes.follow(account, reach, &self.network)
            && let Some(listed) = self.cached_events.get("projects.snapshot")
        {
            self.suggest_projects(listed);
        }
        if self.notes.state() != before {
            self.emit(self.notes_state());
        }
    }

    pub(super) fn notes_orphan(&mut self) {
        let deleted = self
            .network
            .deleted_account()
            .and_then(|account| Uuid::parse_str(&account).ok());
        if self.notes.orphan(deleted) {
            self.emit(self.notes_state());
        }
    }

    fn notes_signed(&self) -> (Option<Uuid>, Reach) {
        let signed = self.network.identity().and_then(|identity| {
            Some((Uuid::parse_str(&identity.user_id).ok()?, identity.enrolled))
        });
        let reach = match signed {
            _ if self.network.needs_update() => Reach::Update,
            Some((_, false)) => Reach::Approval,
            Some(_) if self.online => Reach::Synced,
            Some(_) => Reach::Offline,
            None => self
                .network
                .restoring_event()
                .map_or(Reach::SignIn, |restoring| {
                    if restoring["reason"].is_string() {
                        Reach::Offline
                    } else {
                        // The saved sign-in is still on its way, so nothing holds the writing back yet.
                        Reach::Synced
                    }
                }),
        };
        (signed.map(|(user, _)| user), reach)
    }

    pub(super) fn notes_state(&self) -> Value {
        self.notes.state().map_or_else(
            || json!({"type":"notes.state"}),
            |notebook| json!({"type":"notes.state","notebook":notebook}),
        )
    }

    pub(super) fn notes_send(&self, notebook: u64, frame: &str) {
        self.notes.frame(notebook, frame);
    }

    pub(super) fn notes_changed(&self, notice: &Value) {
        self.notes
            .project_changed(notice.get("sequence").and_then(Value::as_u64));
    }

    pub(super) fn suggest_projects(&self, listed: &Value) {
        let names = listed["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|project| project["name"].as_str().map(str::to_owned))
            .collect();
        self.notes.suggest(names);
    }

    pub(super) fn notes_frames(&self, frames: Vec<String>) {
        for frame in frames {
            self.emit(json!({"type":"notes.frame","frame":frame}));
        }
    }
}
