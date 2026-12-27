//! What this device holds of each project.

use tokio::sync::MutexGuard;
use uuid::Uuid;

use super::{
    CachedProject, Content, ContentPage, Item, KEPT_MESSAGES, ProjectCache, SHOWN_MESSAGES,
    hidden::Hidden, no_keys,
};
use crate::{
    limits::PROJECT_ITEM_BYTES,
    network::{Error, Result, http::Credentials, invalid},
    projects::{
        self, Payload, Snapshot,
        crypto::{Secret, VerifiedState},
    },
};

impl ContentPage {
    pub(super) fn read_through(&self, after: u64) -> Result<u64> {
        let last = self.items.last().map(|item| item.sequence);
        if self.has_more {
            last.filter(|last| *last > after)
                .ok_or_else(|| invalid("Project history did not advance."))
        } else {
            Ok(last.unwrap_or(after).max(self.sequence))
        }
    }
}

impl CachedProject {
    pub(super) fn newest(&self) -> Result<&VerifiedState> {
        let newest = self.states.last_key_value();
        newest.map(|(_, state)| state).ok_or_else(no_keys)
    }

    pub(super) fn version(&self) -> u64 {
        self.newest().map_or(0, |state| state.state.version)
    }

    pub(super) fn key_maker_left(&self) -> bool {
        let Ok(current) = self.newest() else {
            return false;
        };
        self.states
            .values()
            .find(|state| state.state.epoch == current.state.epoch)
            .is_some_and(|opener| !current.state.members.contains_key(&opener.state.author_id))
    }
}

impl Credentials {
    /// What this device holds of the projects. A device that got new keys starts again.
    pub(super) async fn projects(&self) -> Result<MutexGuard<'_, ProjectCache>> {
        let cache = self.account.projects.lock().await;
        (cache.device == self.keys.device_id)
            .then_some(cache)
            .ok_or(Error::Stale)
    }
}

impl ProjectCache {
    pub(super) fn for_device(credentials: &Credentials) -> Self {
        Self {
            user: credentials.user_id.clone(),
            device: credentials.keys.device_id.clone(),
            ..Self::default()
        }
    }

    pub(super) fn sequence(&self, project: Uuid) -> Option<u64> {
        self.contents.get(&project).map(|content| content.sequence)
    }

    pub(super) fn decrypt(
        &self,
        project: Uuid,
        content: &mut Content,
        items: &[Item],
    ) -> Result<()> {
        let cached = self.projects.get(&project).ok_or_else(no_keys)?;
        items
            .iter()
            .try_for_each(|item| content.take(cached, project, item, &self.user))
    }

    pub(super) fn install_pages(
        &mut self,
        project: Uuid,
        replacing: Option<u64>,
        pages: [(bool, Vec<ContentPage>); 3],
    ) -> Result<bool> {
        if self.sequence(project) != replacing {
            return Ok(false);
        }
        let mut content = Content::default();
        let mut first = None;
        for (is_message, pages) in pages {
            for page in pages {
                first = Some(first.map_or(page.sequence, |seen: u64| seen.min(page.sequence)));
                content.history_trimmed |= page.history_trimmed;
                content.clear(page.cleared_position);
                self.decrypt(project, &mut content, &page.items)?;
                if is_message {
                    // Only the message page describes which messages were actually read.
                    content.last_message_purge_sequence = page.last_message_purge_sequence;
                    content.has_older = page.has_more;
                }
            }
        }
        if self.contents.get(&project).is_some_and(|prior| {
            prior.last_message_purge_sequence > content.last_message_purge_sequence
        }) {
            return Err(Error::Busy);
        }
        content.sequence = first.unwrap_or_default();
        self.contents.insert(project, content);
        Ok(true)
    }

    pub(super) fn merge(
        &mut self,
        project: Uuid,
        page: &ContentPage,
        sequence: u64,
    ) -> Result<bool> {
        let cached = self.projects.get(&project).ok_or_else(no_keys)?;
        let content = self.contents.get_mut(&project).ok_or(Error::Stale)?;
        let cleared = content.clear(page.cleared_position);
        for item in &page.items {
            content.take(cached, project, item, &self.user)?;
        }
        content.sequence = content.sequence.max(sequence);
        content.history_trimmed |= page.history_trimmed;
        content.trim();
        Ok(cleared)
    }

    pub(super) fn absorb(&mut self, project: Uuid, item: &Item) {
        if let (Some(cached), Some(content)) =
            (self.projects.get(&project), self.contents.get_mut(&project))
            && item.sequence == content.sequence + 1
            && content.take(cached, project, item, &self.user).is_ok()
        {
            content.sequence = item.sequence;
        }
    }

    pub(super) fn show(&mut self, project: Uuid) -> Result<Snapshot> {
        let content = self.contents.get_mut(&project).ok_or_else(not_loaded)?;
        Ok(content.show(project))
    }

    pub(super) fn view(&self, project: Uuid) -> Result<Snapshot> {
        let content = self.contents.get(&project).ok_or_else(not_loaded)?;
        Ok(content.view(project, Vec::new(), Vec::new(), content.has_older))
    }

    pub(super) fn message(&self, project: Uuid, id: &str) -> Option<&projects::Message> {
        let mut messages = self.contents.get(&project)?.messages.values();
        messages.find(|message| message.id == id)
    }

    pub(super) fn message_at(&self, project: Uuid, position: u64) -> Option<projects::Message> {
        let content = self.contents.get(&project)?;
        content.messages.get(&position).cloned()
    }

    pub(super) fn forget(&mut self, project: Uuid) {
        self.projects.remove(&project);
        self.contents.remove(&project);
        self.hidden
            .retain(|kind, kept| *kind == Hidden::Speech || *kept != project);
    }

    pub(super) fn forget_hidden(&mut self, project: Uuid) {
        self.forget(project);
        self.hidden.retain(|_, kept| *kept != project);
    }

    pub(super) fn remember_older(&mut self, project: Uuid, older: &Content) {
        if let Some(content) = self.contents.get_mut(&project) {
            for message in older.messages.values() {
                content.remember_shown(message);
            }
        }
    }

    pub(super) fn key_maker_left(&self, project: Uuid) -> bool {
        self.projects
            .get(&project)
            .is_some_and(CachedProject::key_maker_left)
    }

    pub(super) fn writing_key(&self, project: Uuid) -> Result<WritingKey> {
        self.projects
            .get(&project)
            .filter(|cached| !cached.key_maker_left())
            .and_then(|cached| {
                let state = &cached.newest().ok()?.state;
                let key = cached.keys.get(&state.epoch)?.clone();
                Some(WritingKey {
                    version: state.version,
                    epoch: state.epoch,
                    key,
                })
            })
            .ok_or(Error::ProjectKeysPending)
    }
}

/// The newest key of a project: what this device encrypts with when it writes there.
pub(super) struct WritingKey {
    pub(super) version: u64,
    pub(super) epoch: u64,
    pub(super) key: Secret,
}

fn not_loaded() -> Error {
    Error::Text(text!("The project is not loaded."))
}

impl Content {
    fn take(
        &mut self,
        cached: &CachedProject,
        project: Uuid,
        item: &Item,
        own: &str,
    ) -> Result<()> {
        let message = |author_name, agent, terminal_id, text, deleted| projects::Message {
            id: item.id.to_string(),
            position: item.position,
            author_id: item.user_id.clone(),
            author_name,
            agent,
            terminal_id,
            text,
            deleted,
            created_at: item.created_at.clone(),
        };
        match cached.payload(project, item, PROJECT_ITEM_BYTES)? {
            Payload::Message {
                text,
                author_name,
                agent,
                terminal_id,
            } if item.kind == "message" => {
                self.keep(message(author_name, agent, terminal_id, text, false));
            }
            Payload::DeletedMessage { agent } if item.kind == "message" => {
                self.last_deletion = self.last_deletion.max(item.sequence);
                self.keep(message(String::new(), agent, None, String::new(), true));
            }
            Payload::Task { mut task } if item.kind == "task" => {
                task.id = item.id.to_string();
                task.version = item.version;
                if self
                    .tasks
                    .get(&task.id)
                    .is_none_or(|known| known.version <= task.version)
                {
                    self.tasks.insert(task.id.clone(), task);
                }
            }
            Payload::Repository { mut repository } if item.kind == "repository" => {
                repository.id = item.id.to_string();
                if projects::providers::linkable(&repository, item.user_id == own) {
                    self.repositories.insert(repository.id.clone(), repository);
                } else {
                    tracing::warn!(item = %item.id, "a project repository names another address than its own, so Kodosi leaves it out");
                }
            }
            Payload::Dosi { .. }
            | Payload::DosiInstructions { .. }
            | Payload::DosiMemory { .. }
            | Payload::Speech { .. }
            | Payload::Note { .. } => {}
            _ => return Err(invalid("Project content has a different type.")),
        }
        Ok(())
    }

    pub(super) fn keep(&mut self, message: projects::Message) {
        let position = message.position;
        if position <= self.cleared_position {
            return;
        }
        let same = |id: &str, author: &str| id == message.id && author == message.author_id;
        if let Some(kept) = self.messages.get(&position) {
            if message.deleted && same(&kept.id, &kept.author_id) {
                if position <= self.shown {
                    self.replacements.insert(position, message.clone());
                }
                self.messages.insert(position, message);
            }
            return;
        }
        if !self.has_older
            || self
                .messages
                .first_key_value()
                .is_none_or(|(&oldest, _)| position >= oldest)
        {
            self.messages.insert(position, message);
        } else if message.deleted
            && self
                .shown_older
                .get(&position)
                .is_some_and(|(id, author)| same(id, author))
        {
            self.replacements.insert(position, message);
        }
    }

    fn remember_shown(&mut self, message: &projects::Message) {
        self.shown_older.insert(
            message.position,
            (message.id.clone(), message.author_id.clone()),
        );
        while self.shown_older.len() > KEPT_MESSAGES {
            self.shown_older.pop_first();
        }
    }

    pub(super) fn clear(&mut self, position: u64) -> bool {
        if position <= self.cleared_position {
            return false;
        }
        self.cleared_position = position;
        let after = position.saturating_add(1);
        let kept = self.messages.split_off(&after);
        if !self.messages.is_empty() {
            self.has_older = false;
        }
        self.messages = kept;
        self.replacements = self.replacements.split_off(&after);
        self.shown_older = self.shown_older.split_off(&after);
        true
    }

    pub(super) fn trim(&mut self) {
        while self.messages.len() > KEPT_MESSAGES
            && let Some((&oldest, _)) = self.messages.first_key_value()
            && oldest <= self.shown
        {
            if let Some(message) = self.messages.remove(&oldest) {
                self.remember_shown(&message);
            }
            self.has_older = true;
        }
    }

    fn view(
        &self,
        project: Uuid,
        messages: Vec<projects::Message>,
        replacements: Vec<projects::Message>,
        has_older: bool,
    ) -> Snapshot {
        Snapshot {
            project_id: project.to_string(),
            messages,
            replacements,
            cleared_position: self.cleared_position,
            last_message_purge_sequence: self.last_message_purge_sequence,
            tasks: self.tasks.values().cloned().collect(),
            repositories: self.repositories.values().cloned().collect(),
            sequence: self.sequence,
            has_older,
            history_trimmed: self.history_trimmed,
        }
    }

    pub(super) fn show(&mut self, project: Uuid) -> Snapshot {
        let newest = self
            .messages
            .keys()
            .rev()
            .nth(SHOWN_MESSAGES - 1)
            .copied()
            .unwrap_or_default();
        let floor = if self.shown == 0 {
            newest
        } else {
            newest.min(self.shown + 1)
        };
        let messages = self
            .messages
            .range(floor..)
            .map(|(_, message)| message.clone())
            .collect();
        let replacements = std::mem::take(&mut self.replacements)
            .into_iter()
            .filter(|(position, _)| *position < floor || !self.messages.contains_key(position))
            .map(|(_, message)| message)
            .collect();
        let has_older = self.has_older || self.messages.range(..floor).next().is_some();
        if let Some((&last, _)) = self.messages.last_key_value() {
            self.shown = self.shown.max(last);
        }
        self.view(project, messages, replacements, has_older)
    }
}
