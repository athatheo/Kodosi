//! The encrypted items of a project: read, shown, written and refreshed.

use std::collections::BTreeSet;

use reqwest::Method;
use serde_json::{Value, json};
use tokio::sync::MutexGuard;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{
    CachedProject, Content, ContentPage, Item, Lookups, PAGE_LIMIT, ProjectCache, SHOWN_MESSAGES,
    cache::WritingKey, hidden::Hidden,
};
use crate::{
    EventBody, identity,
    network::{Error, Result, backend_client::BackendClient, http::Credentials, invalid},
    projects::{Payload, Snapshot, crypto as project_crypto, crypto::VerifiedState},
};

impl CachedProject {
    /// The item, still encrypted, when a device of the person that it names signed it.
    pub(super) fn verify(
        &self,
        project: Uuid,
        item: &Item,
        limit: usize,
    ) -> Result<(&VerifiedState, project_crypto::Content, usize)> {
        let bytes = identity::crypto::decode(&item.body, limit)?;
        let content: project_crypto::Content = serde_json::from_slice(&bytes)?;
        if content.project_id != project
            || content.id != item.id
            || content.kind != item.kind
            || content.version != item.version
            || content.key_version != item.key_version
            || content.author_id != item.user_id
            || content.device_id != item.device_id
        {
            return Err(invalid("Project content has inconsistent identity."));
        }
        let state = self
            .states
            .get(&content.key_version)
            .ok_or_else(|| invalid("Project content keys are missing."))?;
        if state.state.epoch != content.epoch {
            return Err(invalid("Project content refers to another key."));
        }
        let author = state
            .identities
            .get(&content.author_id)
            .and_then(|identity| identity.devices.get(&content.device_id))
            .ok_or_else(|| invalid("The project content author is unavailable."))?;
        project_crypto::verify_signature(
            project_crypto::CONTENT_DOMAIN,
            &bytes,
            &item.signature,
            &author.sig_public_key,
        )?;
        Ok((state, content, bytes.len()))
    }

    pub(super) fn payload(&self, project: Uuid, item: &Item, limit: usize) -> Result<Payload> {
        let (_, content, len) = self.verify(project, item, limit)?;
        let key = self
            .keys
            .get(&content.epoch)
            .ok_or(Error::ProjectKeysPending)?;
        Ok(serde_json::from_slice(&content.decrypt(key, len)?)?)
    }
}

impl BackendClient {
    pub(super) async fn read_page(
        &self,
        credentials: &Credentials,
        project: Uuid,
        query: &str,
    ) -> Result<ContentPage> {
        let page: ContentPage = credentials
            .device()
            .get(&format!("api/projects/{project}/content?{query}"))
            .await?;
        if page.last_message_purge_sequence > page.sequence {
            return Err(invalid("Project removal sequence is ahead of its content."));
        }
        self.ensure_project_keys(credentials, project, Some(page.key_version))
            .await?;
        Ok(page)
    }

    async fn load_kind(
        &self,
        credentials: &Credentials,
        project: Uuid,
        kind: &str,
    ) -> Result<Vec<ContentPage>> {
        let mut pages = Vec::new();
        let mut after = 0;
        loop {
            let query = if kind == "message" {
                format!("kind=message&limit={SHOWN_MESSAGES}&before={}", i64::MAX)
            } else {
                format!("kind={kind}&limit={PAGE_LIMIT}&after={after}")
            };
            let page = self.read_page(credentials, project, &query).await?;
            let has_more = page.has_more;
            let next = page.items.last().map_or(after, |item| item.sequence);
            pages.push(page);
            if kind == "message" || !has_more {
                break;
            }
            if next <= after {
                return Err(invalid("Project history did not advance."));
            }
            after = next;
        }
        Ok(pages)
    }

    pub(super) async fn load_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        replacing: Option<u64>,
        observed_purge: u64,
    ) -> Result<bool> {
        let (messages, tasks, repositories) = tokio::try_join!(
            self.load_kind(credentials, project, "message"),
            self.load_kind(credentials, project, "task"),
            self.load_kind(credentials, project, "repository"),
        )?;
        // The parallel reads can straddle account deletion. Never install a stale
        // message page just because the tasks or repositories were already newer.
        let purge = tasks
            .iter()
            .chain(&repositories)
            .map(|page| page.last_message_purge_sequence)
            .fold(observed_purge, u64::max);
        let mut messages = messages;
        if messages[0].last_message_purge_sequence < purge {
            messages = self.load_kind(credentials, project, "message").await?;
            if messages[0].last_message_purge_sequence < purge {
                return Err(Error::Busy);
            }
        }
        let pages = [(true, messages), (false, tasks), (false, repositories)];
        let mut cache = credentials.projects().await?;
        cache.install_pages(project, replacing, pages)
    }

    pub(super) async fn sync_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        wanted: Option<u64>,
    ) -> Result<bool> {
        self.ensure_project_keys(credentials, project, None).await?;
        let mut changed = false;
        loop {
            let known = credentials
                .projects()
                .await?
                .contents
                .get(&project)
                .map(|content| (content.sequence, content.last_message_purge_sequence));
            let Some((after, purge)) = known else {
                if self.load_project(credentials, project, None, 0).await? {
                    return Ok(true);
                }
                continue;
            };
            if !changed && wanted.is_some_and(|wanted| after >= wanted) {
                return Ok(false);
            }
            let page = self
                .read_page(
                    credentials,
                    project,
                    &format!("limit={PAGE_LIMIT}&after={after}"),
                )
                .await?;
            if page.last_message_purge_sequence < purge {
                return Err(Error::Busy);
            }
            if page.sequence < after || page.last_message_purge_sequence > purge {
                if self
                    .load_project(
                        credentials,
                        project,
                        Some(after),
                        page.last_message_purge_sequence,
                    )
                    .await?
                {
                    return Ok(true);
                }
                continue;
            }
            let next = page.read_through(after)?;
            let mut cache = credentials.projects().await?;
            if cache.sequence(project) != Some(after) {
                continue;
            }
            let cleared = cache.merge(project, &page, next)?;
            changed |= cleared || !page.items.is_empty();
            if !page.has_more {
                return Ok(changed);
            }
        }
    }

    /// Tells the apps what a project shows now. What this device holds of it stays locked until
    /// then, so the news of a project go out in the order in which it changed.
    pub(super) async fn show_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<()> {
        let mut cache = credentials.projects().await?;
        let content = cache.show(project)?;
        self.emit_as(credentials, EventBody::ProjectSnapshot { content });
        Ok(())
    }

    /// The messages before a position. Whoever shows them keeps the lock until they are told, so a
    /// deletion cannot overtake them.
    pub(super) async fn older_messages<'a>(
        &self,
        credentials: &'a Credentials,
        project: Uuid,
        before: u64,
    ) -> Result<(MutexGuard<'a, ProjectCache>, Snapshot)> {
        let query = format!("kind=message&limit={SHOWN_MESSAGES}&before={before}");
        for _ in 0..2 {
            let page = self.read_page(credentials, project, &query).await?;
            let mut cache = credentials.projects().await?;
            let current = cache.contents.get(&project).ok_or(Error::Stale)?;
            // The older page can be the first indication of a purge. Publish the
            // replacement before returning anything from that history.
            if page.last_message_purge_sequence > current.last_message_purge_sequence {
                let replacing = current.sequence;
                drop(cache);
                if self
                    .load_project(
                        credentials,
                        project,
                        Some(replacing),
                        page.last_message_purge_sequence,
                    )
                    .await?
                {
                    self.show_project(credentials, project).await?;
                }
                continue;
            }
            // A deletion can arrive before we know which messages this reader
            // will see. Re-read once if the page predates that deletion.
            if page.sequence < current.last_deletion
                || page.last_message_purge_sequence != current.last_message_purge_sequence
            {
                continue;
            }
            let cleared = current.cleared_position.max(page.cleared_position);
            let mut older = Content::default();
            cache.decrypt(project, &mut older, &page.items)?;
            older.clear(cleared);
            cache.remember_older(project, &older);
            let mut view = cache.view(project)?;
            view.cleared_position = cleared;
            view.has_older = page.has_more && !older.messages.is_empty();
            view.history_trimmed |= page.history_trimmed;
            view.messages = older.messages.into_values().collect();
            return Ok((cache, view));
        }
        Err(Error::Busy)
    }

    /// Reads what is new in a project, and tells it.
    pub(in super::super) async fn refresh_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        wanted: Option<u64>,
        again: Option<&mut Lookups>,
    ) -> Result<()> {
        let hidden = credentials.projects().await?.hides(project).or_else(|| {
            (self
                .pinned_hidden(credentials, Hidden::Speech)
                .ok()
                .flatten()
                == Some(project))
            .then_some(Hidden::Speech)
        });
        if let Some(hidden) = hidden {
            let news = self
                .refresh_hidden(credentials, project, hidden, wanted, again)
                .await?;
            if let Some(news) = news {
                self.emit_as(credentials, news);
            }
            return Ok(());
        }
        let whole = again.is_some();
        let refreshed = async {
            self.refresh_project_keys(credentials, project, again)
                .await?;
            self.sync_project(credentials, project, wanted).await
        }
        .await;
        match refreshed {
            Ok(changed) if changed || whole => self.show_project(credentials, project).await,
            Ok(_) => Ok(()),
            Err(Error::Backend {
                status: 403 | 404, ..
            }) => {
                credentials.projects().await?.forget(project);
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    pub(super) async fn project_write(
        &self,
        credentials: &Credentials,
        project: Uuid,
        id: Uuid,
        expected: u64,
        payload: &Payload,
    ) -> Result<u64> {
        self.ensure_project_keys(credentials, project, None).await?;
        let mut key = self.writing_key(credentials, project).await?;
        let mut written = self
            .put_project_item(credentials, project, id, expected, payload, &key)
            .await;
        if matches!(written, Err(Error::Backend { status: 409, .. })) {
            self.project_keys(credentials, project).await?;
            let newer = self.writing_key(credentials, project).await?;
            if newer.version > key.version {
                key = newer;
                written = self
                    .put_project_item(credentials, project, id, expected, payload, &key)
                    .await;
            }
        }
        let item = written?;
        if let Ok(mut cache) = credentials.projects().await {
            cache.absorb(project, &item);
        }
        Ok(item.sequence)
    }

    pub(super) async fn writing_key(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<WritingKey> {
        if credentials.projects().await?.key_maker_left(project) {
            self.refresh_project_keys(credentials, project, Some(&mut Lookups::default()))
                .await?;
        }
        credentials.projects().await?.writing_key(project)
    }

    async fn put_project_item(
        &self,
        credentials: &Credentials,
        project: Uuid,
        id: Uuid,
        expected: u64,
        payload: &Payload,
        writing: &WritingKey,
    ) -> Result<Item> {
        let mut content = project_crypto::Content {
            project_id: project,
            id,
            kind: payload.kind().into(),
            version: expected + 1,
            key_version: writing.version,
            epoch: writing.epoch,
            author_id: credentials.user_id.clone(),
            device_id: credentials.keys.device_id.clone(),
            nonce: String::new(),
            ciphertext: String::new(),
        };
        if matches!(payload, Payload::Speech { .. }) {
            credentials.projects().await?.check_speech(project)?;
        }
        content.encrypt(&writing.key, &Zeroizing::new(serde_json::to_vec(payload)?))?;
        let (body, signature) =
            project_crypto::sign(project_crypto::CONTENT_DOMAIN, &credentials.keys, &content)?;
        let mut request =
            json!({"expectedVersion": expected, "deviceId": credentials.keys.device_id});
        request["body"] = Value::String(body);
        request["signature"] = Value::String(signature);
        credentials
            .device()
            .ask(
                Method::PUT,
                &format!("api/projects/{project}/content/{id}"),
                request,
            )
            .await
    }

    pub(in super::super) async fn projects_to_refresh(
        credentials: &Credentials,
        listed: BTreeSet<Uuid>,
        scope: Option<&BTreeSet<Uuid>>,
    ) -> BTreeSet<Uuid> {
        let mut projects = listed;
        if let Ok(cache) = credentials.projects().await {
            projects.extend(cache.projects.keys());
            projects.extend(cache.hidden.values());
        }
        if let Some(scope) = scope {
            projects.retain(|project| scope.contains(project));
        }
        projects
    }
}
