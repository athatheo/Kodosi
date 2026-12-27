//! What a person does in a project.

use reqwest::Method;
use serde_json::json;
use uuid::Uuid;

use crate::{
    EventBody,
    network::{
        Error, Result,
        backend_client::{BackendClient, commands::Done, named},
        http::Credentials,
    },
    projects::{
        Action, Issue, Message, Payload, Repository, Snapshot, Task, TaskChange, providers,
    },
    protocol::Reply,
};

/// The item that an action is about, and the place of what it wrote.
#[derive(Default)]
struct Acted {
    item: Option<String>,
    written: Option<u64>,
}

impl Acted {
    fn nothing_new(item: String) -> Self {
        Self {
            item: Some(item),
            written: None,
        }
    }
}

/// One action in a project and the person who asked for it.
struct Act<'a> {
    backend: &'a BackendClient,
    credentials: &'a Credentials,
    project: Uuid,
    /// New items get the id of the request.
    request: &'a str,
}

impl Act<'_> {
    async fn view(&self) -> Result<Snapshot> {
        self.credentials.projects().await?.view(self.project)
    }

    /// Writes an item of the project. `expected` is the version that the item has now.
    async fn write(&self, id: &str, expected: u64, payload: Payload) -> Result<Acted> {
        let item = named(id)?;
        let written = self
            .backend
            .project_write(self.credentials, self.project, item, expected, &payload)
            .await?;
        Ok(Acted {
            item: Some(item.to_string()),
            written: Some(written),
        })
    }

    async fn post(
        &self,
        text: String,
        terminal_id: Option<String>,
        agent: Option<String>,
    ) -> Result<Acted> {
        let author_name = self.credentials.display_name.clone();
        let message = Payload::Message {
            text,
            author_name,
            agent,
            terminal_id,
        };
        let written = self.write(self.request, 0, message).await;
        // An earlier try can have arrived, and only its answer got lost.
        if matches!(written, Err(Error::Backend { status: 409, .. })) && self.is_posted().await? {
            return Ok(Acted::nothing_new(self.request.to_owned()));
        }
        written
    }

    async fn is_posted(&self) -> Result<bool> {
        self.backend
            .sync_project(self.credentials, self.project, None)
            .await?;
        let cache = self.credentials.projects().await?;
        Ok(cache.message(self.project, self.request).is_some())
    }

    async fn delete_message(&self, message_id: String) -> Result<Acted> {
        let cache = self.credentials.projects().await?;
        let kept = cache.message(self.project, &message_id).cloned();
        drop(cache);
        if kept.as_ref().is_some_and(|message| message.deleted) {
            return Ok(Acted::nothing_new(message_id));
        }
        let agent = kept.and_then(|message| message.agent);
        self.write(&message_id, 1, Payload::DeletedMessage { agent })
            .await
    }

    async fn clear_conversation(&self) -> Result<Acted> {
        let position = self.credentials.projects().await?.sequence(self.project);
        let body = json!({"position":position.unwrap_or_default()});
        let path = format!("api/projects/{}/cleared", self.project);
        let device = self.credentials.device();
        device.tell(Method::PUT, &path, body).await?;
        self.backend
            .sync_project(self.credentials, self.project, None)
            .await?;
        Ok(Acted::default())
    }

    async fn create_task(
        &self,
        title: String,
        description: String,
        repository_ids: Vec<String>,
        terminal_id: Option<String>,
        issue_repository_id: Option<String>,
    ) -> Result<Acted> {
        let mut task = new_task(self.request, title, description, repository_ids);
        task.terminal_id = terminal_id;
        if let Some(id) = issue_repository_id {
            let seen = self.view().await?;
            let repository = repository(&seen, &id)?;
            let client = &self.backend.web()?;
            let issue =
                providers::create_issue(client, repository, &task.title, &task.description).await?;
            if !task.repository_ids.contains(&id) {
                task.repository_ids.insert(0, id);
            }
            apply_linked_issue(&mut task, repository, issue);
        }
        self.write(self.request, 0, Payload::Task { task }).await
    }

    async fn task_from_message(&self, position: u64) -> Result<Acted> {
        let message = self
            .backend
            .message_at(self.credentials, self.project, position)
            .await?;
        let (title, description) = message.as_task();
        let task = new_task(self.request, title, description, Vec::new());
        self.write(self.request, 0, Payload::Task { task }).await
    }

    async fn update_task(
        &self,
        task_id: String,
        change: TaskChange,
        note: Option<String>,
        terminal_id: Option<String>,
    ) -> Result<Acted> {
        let seen = self.view().await?;
        let mut task = seen
            .tasks
            .into_iter()
            .find(|task| task.id == task_id)
            .ok_or_else(|| Error::Text(text!("This task is unavailable.")))?;
        match change {
            TaskChange::Claim => {
                let sessions = &self.credentials.account.state().sessions;
                let live = |id: &str| named(id).is_ok_and(|id| sessions.contains_key(&id));
                let name = self.credentials.display_name.clone();
                task.claim(&self.credentials.user_id, name, terminal_id, live)
                    .map_err(Error::Text)?;
            }
            TaskChange::Release => {
                task.assigned_to = None;
                task.assigned_name = None;
                task.terminal_id = None;
            }
            TaskChange::Close => task.closed = true,
            TaskChange::Reopen => task.closed = false,
        }
        if note.is_some() {
            task.note = note;
        }
        if let Some(issue) = &task.issue {
            let repository = seen
                .repositories
                .iter()
                .find(|repo| repo.id == issue.repository_id)
                .ok_or_else(|| Error::Text(text!("The task's repository is unavailable.")))?;
            let client = &self.backend.web()?;
            let updated = providers::update_issue(client, repository, issue.number, change).await?;
            apply_linked_issue(&mut task, repository, updated);
        }
        self.write(&task_id, task.version, Payload::Task { task })
            .await
    }

    async fn add_repository(&self, url: String, provider: Option<String>) -> Result<Acted> {
        let mut repository = providers::repository(&url, provider.as_deref())?;
        let same = |known: &&Repository| known.url.eq_ignore_ascii_case(&repository.url);
        if let Some(existing) = self.view().await?.repositories.iter().find(same) {
            return Ok(Acted::nothing_new(existing.id.clone()));
        }
        repository.id = named(self.request)?.to_string();
        self.write(self.request, 0, Payload::Repository { repository })
            .await
    }

    async fn issues(&self, repository_id: String) -> Result<Done> {
        let seen = self.view().await?;
        let repository = repository(&seen, &repository_id)?;
        let client = &self.backend.web()?;
        let issues = Some(providers::issues(client, repository, None).await?);
        Ok(Done::with(Reply::Acted {
            item_id: None,
            issues,
        }))
    }

    async fn import_issue(&self, repository_id: String, number: u64) -> Result<Acted> {
        let seen = self.view().await?;
        let repository = repository(&seen, &repository_id)?;
        let client = &self.backend.web()?;
        let issue = providers::issues(client, repository, Some(number))
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| Error::Text(text!("This issue is unavailable.")))?;
        let same = |task: &&Task| {
            let linked = task.issue.as_ref();
            linked.is_some_and(|linked| linked.url == issue.url)
        };
        if let Some(existing) = seen.tasks.iter().find(same) {
            return Ok(Acted::nothing_new(existing.id.clone()));
        }
        let mut task = new_task(
            self.request,
            String::new(),
            String::new(),
            vec![repository_id],
        );
        apply_linked_issue(&mut task, repository, issue);
        self.write(self.request, 0, Payload::Task { task }).await
    }
}

impl BackendClient {
    /// Does what a person asked for in a project, and tells what the project shows then.
    pub(in super::super) async fn act_in_project(
        &self,
        project: Uuid,
        request: &str,
        action: Action,
    ) -> Result<Done> {
        let credentials = self.credentials()?;
        self.refresh_project_keys(&credentials, project, None)
            .await?;
        let loaded = credentials.projects().await?.sequence(project).is_some();
        let refreshed = !(loaded && matches!(action, Action::Post { .. }))
            && self.sync_project(&credentials, project, None).await?;
        // What is new shows also when the action fails or answers with something else.
        if refreshed && !matches!(action, Action::Read { before: None }) {
            self.show_project(&credentials, project).await?;
        }
        let act = Act {
            backend: self,
            credentials: &credentials,
            project,
            request,
        };
        let acted = match action {
            Action::Read { before: None } => {
                #[cfg(feature = "host")]
                self.sync_linked_issues(&credentials, project, &act.view().await?)
                    .await;
                Acted::default()
            }
            Action::Read {
                before: Some(before),
            } => {
                let older = self.older_messages(&credentials, project, before);
                let (_told_first, content) = older.await?;
                let request_id = request.to_owned();
                let earlier = EventBody::ProjectEarlier {
                    request_id,
                    content,
                };
                self.emit_as(&credentials, earlier);
                return Ok(().into());
            }
            Action::Post {
                text,
                terminal_id,
                agent,
                ..
            } => act.post(text, terminal_id, agent).await?,
            Action::DeleteMessage { message_id } => act.delete_message(message_id).await?,
            Action::ClearConversation => act.clear_conversation().await?,
            Action::CreateTask {
                title,
                description,
                repository_ids,
                terminal_id,
                issue_repository_id,
            } => {
                act.create_task(
                    title,
                    description,
                    repository_ids,
                    terminal_id,
                    issue_repository_id,
                )
                .await?
            }
            Action::TaskFromMessage { position } => act.task_from_message(position).await?,
            Action::UpdateTask {
                task_id,
                change,
                note,
                terminal_id,
            } => act.update_task(task_id, change, note, terminal_id).await?,
            Action::AddRepository { url, provider } => act.add_repository(url, provider).await?,
            Action::Issues { repository_id } => return act.issues(repository_id).await,
            Action::ImportIssue {
                repository_id,
                number,
            } => act.import_issue(repository_id, number).await?,
        };
        if acted.written.is_some() {
            self.sync_project(&credentials, project, acted.written)
                .await?;
        }
        self.show_project(&credentials, project).await?;
        Ok(acted.item.map_or_else(
            || ().into(),
            |item| {
                Done::with(Reply::Acted {
                    item_id: Some(item),
                    issues: None,
                })
            },
        ))
    }

    /// The message can stand on an older page that only the app holds.
    async fn message_at(
        &self,
        credentials: &Credentials,
        project: Uuid,
        position: u64,
    ) -> Result<Message> {
        let kept = credentials.projects().await?.message_at(project, position);
        let message = match kept {
            Some(message) => Some(message),
            None => {
                let before = position.saturating_add(1);
                let (_, page) = self.older_messages(credentials, project, before).await?;
                let mut messages = page.messages.into_iter();
                messages.find(|message| message.position == position)
            }
        };
        message
            .filter(|message| !message.deleted)
            .ok_or_else(|| Error::Text(text!("This message is unavailable.")))
    }
}

fn repository<'a>(seen: &'a Snapshot, id: &str) -> Result<&'a Repository> {
    seen.repositories
        .iter()
        .find(|repository| repository.id == id)
        .ok_or_else(|| Error::Text(text!("This repository is unavailable.")))
}

fn new_task(id: &str, title: String, description: String, repository_ids: Vec<String>) -> Task {
    Task {
        id: id.to_owned(),
        version: 1,
        title,
        description,
        closed: false,
        assigned_to: None,
        assigned_name: None,
        terminal_id: None,
        repository_ids,
        note: None,
        issue: None,
    }
}

pub(super) fn apply_linked_issue(task: &mut Task, repository: &Repository, issue: Issue) {
    task.title.clone_from(&issue.title);
    task.description.clone_from(&issue.body);
    task.closed = issue.closed;
    task.assigned_name = (!issue.assignees.is_empty()).then(|| issue.assignees.join(", "));
    task.assigned_to = issue
        .assignees
        .first()
        .map(|login| format!("{}:{}:{login}", repository.provider, repository.host));
    task.issue = Some(issue);
}
