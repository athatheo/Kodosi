//! The tasks of a project that follow issues of GitHub and Gitea. Only a computer has their tokens.

use std::{collections::BTreeMap, time::Duration};

use futures_util::stream::{self, StreamExt as _};
use uuid::Uuid;

use super::actions::apply_linked_issue;
use crate::{
    network::{
        Error, Result,
        backend_client::{BackendClient, named},
        http::Credentials,
    },
    projects::{Issue, Payload, Repository, Snapshot, Task, providers},
};

const CHECK: Duration = Duration::from_secs(30);

impl BackendClient {
    /// Reads the linked issues beside the work that shows the project, and writes what changed.
    pub(super) async fn sync_linked_issues(
        &self,
        credentials: &Credentials,
        project: Uuid,
        seen: &Snapshot,
    ) {
        let linked: Vec<(Task, Repository)> = seen
            .tasks
            .iter()
            .filter_map(|task| {
                let issue = task.issue.as_ref()?;
                let mut repositories = seen.repositories.iter();
                let repository = repositories.find(|repo| repo.id == issue.repository_id)?;
                Some((task.clone(), repository.clone()))
            })
            .collect();
        if linked.is_empty() || !credentials.checks_issues(project).await {
            return;
        }
        let this = self.clone();
        let credentials = credentials.clone();
        tokio::spawn(async move {
            let syncing = async {
                let updates = this.linked_issue_updates(linked).await?;
                if updates.is_empty() {
                    return Ok(());
                }
                let _operation = this.settled().await?;
                credentials.check()?;
                let written = this
                    .write_linked_issues(&credentials, project, updates)
                    .await?;
                if written.is_some() {
                    this.sync_project(&credentials, project, written).await?;
                    this.show_project(&credentials, project).await?;
                }
                Ok::<_, Error>(())
            };
            let lifetime = &credentials.account.lifetime;
            if let Some(Err(error)) = lifetime.run_until_cancelled(syncing).await {
                tracing::debug!(%error, "linked issue refresh will retry");
            }
        });
    }

    async fn linked_issue_updates(
        &self,
        linked: Vec<(Task, Repository)>,
    ) -> Result<Vec<(Task, Repository, Issue)>> {
        let mut tokens = BTreeMap::new();
        for (_, repository) in &linked {
            let service = service(repository);
            if service.1.is_some() && !tokens.contains_key(&service) {
                let token = providers::token_for(repository).await.ok().flatten();
                tokens.insert(service, token);
            }
        }
        let (client, tokens) = (&self.web()?, &tokens);
        Ok(stream::iter(linked)
            .map(|(task, repository)| async move {
                let token = tokens.get(&service(&repository)).and_then(Option::as_ref);
                let number = task.issue.as_ref().map(|issue| issue.number);
                let token = token.map(|token| token.as_str());
                let latest = providers::issues_with_token(client, &repository, number, token).await;
                match latest {
                    Ok(issues) => Some((task, repository, issues.into_iter().next()?)),
                    Err(error) => {
                        tracing::debug!(%error, "linked issue refresh will retry");
                        None
                    }
                }
            })
            .buffer_unordered(4)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .flatten()
            .filter(|(task, _, latest)| task.issue.as_ref() != Some(latest))
            .collect())
    }

    async fn write_linked_issues(
        &self,
        credentials: &Credentials,
        project: Uuid,
        updates: Vec<(Task, Repository, Issue)>,
    ) -> Result<Option<u64>> {
        let mut written = None;
        for (mut task, repository, latest) in updates {
            apply_linked_issue(&mut task, &repository, latest);
            let (id, version) = (named(&task.id)?, task.version);
            match self
                .project_write(credentials, project, id, version, &Payload::Task { task })
                .await
            {
                Ok(sequence) => written = written.max(Some(sequence)),
                Err(Error::Backend { status: 409, .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(written)
    }
}

/// Who gets the token of a repository: its provider at its own address.
fn service(repository: &Repository) -> (String, Option<String>) {
    let address = reqwest::Url::parse(&repository.url).ok();
    let origin = address.map(|url| url.origin().ascii_serialization());
    (repository.provider.clone(), origin)
}

impl Credentials {
    /// Whether it is time to look at the linked issues of a project. Then the next look waits.
    async fn checks_issues(&self, project: Uuid) -> bool {
        let Ok(mut cache) = self.projects().await else {
            return false;
        };
        let Some(cached) = cache.projects.get_mut(&project) else {
            return false;
        };
        let due = cached
            .issues_checked
            .is_none_or(|checked| checked.elapsed() >= CHECK);
        if due {
            cached.issues_checked = Some(tokio::time::Instant::now());
        }
        due
    }
}
