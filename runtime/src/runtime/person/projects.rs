//! What is new for this person in their projects.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

use tokio::time::Instant;
use uuid::Uuid;

use crate::{
    EventBody,
    network::Marked,
    projects::Snapshot,
    protocol::{ProjectEntry, ProjectNews},
    runtime::{Runtime, sessions::unread::UnreadMarks},
    saver::Saver,
};

/// How far each account has seen its projects, by the position of a message.
pub(in crate::runtime) struct Seen {
    accounts: BTreeMap<String, BTreeMap<String, u64>>,
    saver: Saver,
}

impl Seen {
    fn load(data_root: &Path) -> Self {
        let (accounts, saver) = Saver::load(
            data_root.join("network").join("room-seen.json"),
            "which project messages were seen",
        );
        Self { accounts, saver }
    }

    fn of(&self, user: &str, project: &str) -> Option<u64> {
        self.accounts.get(user)?.get(project).copied()
    }

    fn raise(&mut self, user: &str, project: &str, position: u64) {
        if self.of(user, project).is_none_or(|seen| seen < position) {
            let seen = self.accounts.entry(user.to_owned()).or_default();
            seen.insert(project.to_owned(), position);
            self.saver.save_json(&self.accounts);
        }
    }

    pub(in crate::runtime) async fn saved(&self) {
        self.saver.saved().await;
    }
}

pub(in crate::runtime) struct Projects {
    pub(in crate::runtime) seen: Seen,
    /// The projects that the person marked as unread.
    pub(in crate::runtime) marks: UnreadMarks,
    news: HashMap<String, UnreadMessages>,
}

#[derive(Default)]
struct UnreadMessages {
    last_purge: u64,
    positions: BTreeSet<u64>,
}

impl Projects {
    pub(in crate::runtime) fn load(data_root: &Path) -> Self {
        Self {
            seen: Seen::load(data_root),
            marks: UnreadMarks::default(),
            news: HashMap::new(),
        }
    }

    pub(in crate::runtime) fn forget_account(&mut self) {
        self.marks = UnreadMarks::default();
        self.news.clear();
    }

    /// Writes what is new into the entry of a project. Says whether that changed.
    pub(in crate::runtime) fn note(&self, project: &mut ProjectEntry) -> bool {
        let news = self
            .news
            .get(&project.id)
            .map_or(0, |news| news.positions.len());
        let new_messages = u32::try_from(news).unwrap_or(u32::MAX);
        let unread = news > 0 || self.marks.contains(&project.id);
        let before = (project.unread, project.new_messages);
        (project.unread, project.new_messages) = (unread, new_messages);
        before != (unread, new_messages)
    }

    fn hear(&mut self, user: &str, content: &Snapshot) {
        let id = &content.project_id;
        let unread = self.news.entry(id.clone()).or_default();
        if content.last_message_purge_sequence < unread.last_purge {
            return;
        }
        let news = &mut unread.positions;
        if unread.last_purge < content.last_message_purge_sequence {
            unread.last_purge = content.last_message_purge_sequence;
            news.clear();
        }
        let changed = content.messages.iter().chain(&content.replacements);
        for message in changed.filter(|message| !message.is_by(user)) {
            if message.deleted {
                news.remove(&message.position);
            } else {
                news.insert(message.position);
            }
        }
        let seen = self.seen.of(user, id);
        // What was there before the person came is not new.
        let history = seen.or_else(|| news.last().copied()).unwrap_or_default();
        let seen = history.max(content.cleared_position);
        self.seen.raise(user, id, seen);
        news.retain(|position| *position > seen);
    }

    /// The person saw all of the project.
    fn see(&mut self, user: &str, project: &str) {
        if let Some(unread) = self.news.get_mut(project)
            && let Some(newest) = unread.positions.last()
        {
            self.seen.raise(user, project, *newest);
            unread.positions.clear();
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn take_project_marks(
        &mut self,
        projects: &[ProjectEntry],
        marked: BTreeSet<String>,
    ) {
        let present = projects
            .iter()
            .map(|project| project.id.clone())
            .collect::<BTreeSet<_>>();
        self.projects.news.retain(|id, _| present.contains(id));
        self.here.projects_listed(&present);
        let looked = self.looked_projects();
        self.projects.marks.listed(marked, &looked);
    }

    pub(in crate::runtime) fn project_mark(&mut self, project: Uuid, unread: bool) {
        let id = project.to_string();
        let looked = unread && self.looked_projects().contains(&id);
        if self.projects.marks.set(&id, unread, looked) {
            self.tell_project_news();
        }
    }

    /// Tells the apps what is new in the projects, as far as that changed.
    pub(in crate::runtime) fn tell_project_news(&mut self) {
        let mut news = Vec::new();
        for project in self.lists.projects_mut() {
            if self.projects.note(project) {
                news.push(ProjectNews {
                    id: project.id.clone(),
                    unread: project.unread,
                    new_messages: project.new_messages,
                });
            }
        }
        if !news.is_empty() {
            self.emit(EventBody::ProjectsNews { news });
        }
    }

    pub(in crate::runtime) fn content_changed(&mut self, content: &Snapshot) {
        let Some(user) = self.scope.user.as_deref() else {
            return;
        };
        self.projects.hear(user, content);
        if self.looked_projects().contains(&content.project_id) {
            self.projects.see(user, &content.project_id);
        }
        self.tell_project_news();
    }

    pub(in crate::runtime) fn see_project(&mut self, project: &str) {
        if let Some(user) = self.scope.user.as_deref() {
            self.projects.see(user, project);
            self.tell_project_news();
        }
    }

    /// While the person has the end of a conversation before them, nothing in it is new.
    pub(in crate::runtime) fn see_projects(&mut self, now: Instant) {
        let looked = self.looked_projects();
        for id in &looked {
            self.see_project(id);
        }
        for id in self.projects.marks.look(&looked, now) {
            if let Ok(id) = Uuid::parse_str(&id) {
                self.take_back_mark(Marked::Project(id));
            }
        }
    }
}
