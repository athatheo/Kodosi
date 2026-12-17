use aws_lc_rs::signature::{ML_DSA_65, VerificationAlgorithm as _};
use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::identity::keys::PROJECT_PUBLIC_BYTES;
use crate::projects::{
    self, Action, Payload, Snapshot,
    crypto::{self as project_crypto, Secret, SignedState, State as KeyState, VerifiedState},
};
use serde::{Deserialize, Serialize};

const MEMBER_CHECK: Duration = Duration::from_mins(5);
const PAGE_LIMIT: usize = 200;
const SHOWN_MESSAGES: usize = 100;
const KEPT_MESSAGES: usize = 1000;

#[derive(Default)]
pub(crate) struct ProjectCache {
    generation: u64,
    projects: BTreeMap<Uuid, CachedProject>,
    contents: BTreeMap<Uuid, Content>,
    registered: Option<String>,
    hidden: BTreeMap<Hidden, Uuid>,
}
#[derive(Clone, Default)]
struct CachedProject {
    states: BTreeMap<u64, VerifiedState>,
    keys: BTreeMap<u64, Secret>,
    #[cfg(feature = "host")]
    issues_checked: Option<tokio::time::Instant>,
    members_checked: Option<tokio::time::Instant>,
}
#[derive(Default)]
struct Content {
    sequence: u64,
    messages: BTreeMap<u64, projects::Message>,
    replacements: BTreeMap<u64, projects::Message>,
    shown_older: BTreeMap<u64, (String, String)>,
    tasks: BTreeMap<String, projects::Task>,
    repositories: BTreeMap<String, projects::Repository>,
    has_older: bool,
    history_trimmed: bool,
    cleared_position: u64,
    shown: u64,
}
#[derive(Default)]
pub(super) struct Lookups {
    bundles: BTreeMap<String, IdentityBundle>,
    keys: BTreeMap<String, Vec<RecipientKey>>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: Uuid,
    kind: String,
    version: u64,
    sequence: u64,
    position: u64,
    key_version: u64,
    user_id: String,
    device_id: String,
    created_at: String,
    body: String,
    signature: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyHistory {
    owner_user_id: String,
    members: Vec<String>,
    version: u64,
    states: Vec<SignedState>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContentPage {
    sequence: u64,
    key_version: u64,
    has_more: bool,
    history_trimmed: bool,
    cleared_position: u64,
    items: Vec<Item>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecipientKey {
    user_id: String,
    device_id: String,
    public_key: String,
    signature: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectMember {
    pub(crate) user_id: String,
    #[serde(default)]
    pub(crate) handle: String,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Head {
    version: u64,
    hash: String,
    owner_root: Option<identity::pins::Root>,
}
type Heads = BTreeMap<String, BTreeMap<Uuid, Head>>;

struct Standing {
    members: BTreeMap<String, IdentityBundle>,
    identities: BTreeMap<String, VerifiedIdentity>,
    replaced: BTreeSet<String>,
}

impl ContentPage {
    fn read_through(&self, after: u64) -> Result<u64> {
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
    fn key_maker_left(&self) -> bool {
        let Some((_, current)) = self.states.last_key_value() else {
            return false;
        };
        self.states
            .values()
            .find(|state| state.state.epoch == current.state.epoch)
            .is_some_and(|opener| !current.state.members.contains_key(&opener.state.author_id))
    }
}

impl ProjectCache {
    fn current(&self, credentials: &Credentials) -> Result<()> {
        (self.generation == credentials.generation).ok_or(Error::Stale)
    }

    fn sequence(&self, credentials: &Credentials, project: Uuid) -> Result<Option<u64>> {
        self.current(credentials)?;
        Ok(self.contents.get(&project).map(|content| content.sequence))
    }

    fn decrypt(
        &self,
        credentials: &Credentials,
        project: Uuid,
        content: &mut Content,
        items: &[Item],
    ) -> Result<()> {
        self.current(credentials)?;
        let cached = self
            .projects
            .get(&project)
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        items
            .iter()
            .try_for_each(|item| content.take(cached, project, item, &credentials.user_id))
    }

    fn install_pages(
        &mut self,
        credentials: &Credentials,
        project: Uuid,
        replacing: Option<u64>,
        pages: [(bool, Vec<ContentPage>); 3],
    ) -> Result<bool> {
        if self.sequence(credentials, project)? != replacing {
            return Ok(false);
        }
        let mut content = Content::default();
        let mut first = None;
        for (is_message, pages) in pages {
            for page in pages {
                first = Some(first.map_or(page.sequence, |seen: u64| seen.min(page.sequence)));
                content.history_trimmed |= page.history_trimmed;
                content.clear(page.cleared_position);
                self.decrypt(credentials, project, &mut content, &page.items)?;
                if is_message {
                    content.has_older = page.has_more;
                }
            }
        }
        content.sequence = first.unwrap_or_default();
        self.contents.insert(project, content);
        Ok(true)
    }

    fn merge(
        &mut self,
        credentials: &Credentials,
        project: Uuid,
        page: &ContentPage,
        sequence: u64,
    ) -> Result<bool> {
        self.current(credentials)?;
        let cached = self
            .projects
            .get(&project)
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        let content = self.contents.get_mut(&project).ok_or(Error::Stale)?;
        let cleared = content.clear(page.cleared_position);
        for item in &page.items {
            content.take(cached, project, item, &credentials.user_id)?;
        }
        content.sequence = content.sequence.max(sequence);
        content.history_trimmed |= page.history_trimmed;
        content.trim();
        Ok(cleared)
    }

    fn absorb(&mut self, credentials: &Credentials, project: Uuid, item: &Item) {
        if self.generation == credentials.generation
            && let (Some(cached), Some(content)) =
                (self.projects.get(&project), self.contents.get_mut(&project))
            && item.sequence == content.sequence + 1
            && content
                .take(cached, project, item, &credentials.user_id)
                .is_ok()
        {
            content.sequence = item.sequence;
        }
    }

    fn show(&mut self, credentials: &Credentials, project: Uuid) -> Result<Snapshot> {
        self.current(credentials)?;
        Ok(self
            .contents
            .get_mut(&project)
            .ok_or_else(|| Error::Text(text!("The project is not loaded.")))?
            .show(project))
    }

    fn view(&self, credentials: &Credentials, project: Uuid) -> Result<Snapshot> {
        self.current(credentials)?;
        let content = self
            .contents
            .get(&project)
            .ok_or_else(|| Error::Text(text!("The project is not loaded.")))?;
        Ok(content.view(project, Vec::new(), Vec::new(), content.has_older))
    }

    fn message(
        &self,
        credentials: &Credentials,
        project: Uuid,
        id: &str,
    ) -> Result<Option<projects::Message>> {
        self.current(credentials)?;
        Ok(self.contents.get(&project).and_then(|content| {
            content
                .messages
                .values()
                .find(|message| message.id == id)
                .cloned()
        }))
    }

    fn remember_older(&mut self, project: Uuid, older: &Content) {
        if let Some(content) = self.contents.get_mut(&project) {
            for message in older.messages.values() {
                content.remember_shown(message);
            }
        }
    }

    fn key_maker_left(&self, project: Uuid) -> bool {
        self.projects
            .get(&project)
            .is_some_and(CachedProject::key_maker_left)
    }

    fn writing_key(&self, credentials: &Credentials, project: Uuid) -> Result<(u64, u64, Secret)> {
        self.current(credentials)?;
        self.projects
            .get(&project)
            .filter(|cached| !cached.key_maker_left())
            .and_then(|cached| {
                let (_, state) = cached.states.last_key_value()?;
                let key = cached.keys.get(&state.state.epoch)?.clone();
                Some((state.state.version, state.state.epoch, key))
            })
            .ok_or_else(|| Error::Text(text!("Project keys are still arriving.")))
    }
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
        match BackendClient::project_payload(cached, project, item)? {
            Payload::Message {
                text,
                author_name,
                agent,
                terminal_id,
            } if item.kind == "message" => {
                self.keep(message(author_name, agent, terminal_id, text, false));
            }
            Payload::DeletedMessage { agent } if item.kind == "message" => {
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

    fn keep(&mut self, message: projects::Message) {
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

    fn clear(&mut self, position: u64) -> bool {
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

    fn trim(&mut self) {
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
            tasks: self.tasks.values().cloned().collect(),
            repositories: self.repositories.values().cloned().collect(),
            sequence: self.sequence,
            has_older,
            history_trimmed: self.history_trimmed,
        }
    }

    fn show(&mut self, project: Uuid) -> Snapshot {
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

mod dosi;
mod hidden;
mod notes;
mod speech;
#[cfg(test)]
#[path = "projects_tests.rs"]
mod tests;

use hidden::Hidden;
#[cfg(test)]
pub(crate) use notes::tests::NotesServer;
pub(crate) use notes::{NoteWrite, NotesPage};

pub(super) fn project_key_proof(user: &str, device: &str, public: &[u8]) -> Result<Vec<u8>> {
    crypto::signed_fields(
        project_crypto::RECIPIENT_DOMAIN,
        &[user.as_bytes(), device.as_bytes(), public],
    )
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Parting {
    own: Vec<Uuid>,
    leave: Vec<Uuid>,
    reject: Vec<Uuid>,
}

fn parting(list: &Value, own: &str, other: &str) -> Result<Parting> {
    let mut parting = Parting::default();
    for project in list["projects"].as_array().into_iter().flatten() {
        let owner = wire::text(project, "ownerUserId")?;
        if owner == own {
            parting.own.push(wire::id(project, "id")?);
        } else if owner == other {
            parting.leave.push(wire::id(project, "id")?);
        }
    }
    for invitation in list["invitations"].as_array().into_iter().flatten() {
        if wire::text(invitation, "inviterUserId")? == other {
            parting.reject.push(wire::id(invitation, "id")?);
        }
    }
    Ok(parting)
}

impl BackendClient {
    pub(super) async fn end_projects_with(
        &self,
        credentials: &Credentials,
        other: &str,
    ) -> Result<()> {
        let parting = parting(&self.project_list().await?, &credentials.user_id, other)?;
        for project in parting.own {
            let member = match self.project_keys(credentials, project).await {
                Ok(cached) => cached
                    .states
                    .last_key_value()
                    .is_some_and(|(_, current)| current.state.members.contains_key(other)),
                Err(error) if self.listed_member(credentials, project, other).await? => {
                    return Err(error);
                }
                Err(_) => false,
            };
            if member {
                self.project_mutation(
                    "project.removeMember",
                    &json!({"requestId": Uuid::now_v7(), "projectId": project, "userId": other}),
                )
                .await?;
            }
        }
        for project in parting.leave {
            self.project_mutation(
                "project.leave",
                &json!({"requestId": Uuid::now_v7(), "projectId": project}),
            )
            .await?;
        }
        for invitation in parting.reject {
            self.project_mutation(
                "project.invitation.reject",
                &json!({"requestId": Uuid::now_v7(), "invitationId": invitation}),
            )
            .await?;
        }
        Ok(())
    }

    async fn listed_member(
        &self,
        credentials: &Credentials,
        project: Uuid,
        user: &str,
    ) -> Result<bool> {
        Ok(self
            .members_of(credentials, project)
            .await?
            .iter()
            .any(|member| member.user_id == user))
    }

    pub(crate) async fn project_members(&self, project: Uuid) -> Result<Vec<ProjectMember>> {
        self.members_of(&self.credentials()?, project).await
    }

    async fn members_of(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<Vec<ProjectMember>> {
        let detail: Value = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/projects/{project}"),
                credentials,
                None,
            )
            .await?;
        Ok(serde_json::from_value(detail["members"].clone())?)
    }

    pub(super) async fn register_project_key(&self, credentials: &Credentials) -> Result<()> {
        {
            let mut cache = self.inner.projects.lock().await;
            if cache.generation != credentials.generation {
                *cache = ProjectCache {
                    generation: credentials.generation,
                    ..ProjectCache::default()
                };
            }
            if cache.registered.as_ref() == Some(&credentials.keys.device_id) {
                return Ok(());
            }
        }
        let proof = project_key_proof(
            &credentials.user_id,
            &credentials.keys.device_id,
            credentials.keys.project_public(),
        )?;
        let signature = crypto::sign(credentials.keys.signing_key(), &proof)?;
        let _response: Value = self.inner.http.device(Method::PUT, "api/me/project-key", credentials,
            Some(json!({"publicKey":BASE64.encode(credentials.keys.project_public()),"signature":BASE64.encode(signature)}))).await?;
        self.inner.projects.lock().await.registered = Some(credentials.keys.device_id.clone());
        Ok(())
    }

    async fn member_bundle(&self, credentials: &Credentials, user: &str) -> Result<IdentityBundle> {
        let bundle: IdentityBundle = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/users/{user}/identity"),
                credentials,
                None,
            )
            .await?;
        if bundle.user_id != user {
            return Err(invalid("The project identity belongs to another user."));
        }
        Ok(bundle)
    }

    async fn trusted_member(
        &self,
        credentials: &Credentials,
        user: &str,
    ) -> Result<(IdentityBundle, VerifiedIdentity)> {
        let trusted = self.fetch_identity_with(credentials, user).await?.root;
        let bundle = self.member_bundle(credentials, user).await?;
        let identity = self.verify_bundle(&bundle, Some(trusted)).await?;
        Ok((bundle, identity))
    }

    async fn project_standing(
        &self,
        credentials: &Credentials,
        previous: &VerifiedState,
        at_ms: u64,
        lookups: &mut Lookups,
    ) -> Result<Standing> {
        let mut standing = Standing {
            members: previous.state.members.clone(),
            identities: previous.identities.clone(),
            replaced: BTreeSet::new(),
        };
        for (user, known) in &previous.state.members {
            let current = match lookups.bundles.get(user) {
                Some(current) => Ok(current.clone()),
                None => self.member_bundle(credentials, user).await,
            };
            let current = match current {
                Ok(current) => {
                    lookups.bundles.insert(user.clone(), current.clone());
                    current
                }
                Err(Error::Backend { status: 400, .. }) => continue,
                Err(Error::Backend {
                    status: 404 | 409, ..
                }) => {
                    standing.replaced.insert(user.clone());
                    continue;
                }
                Err(error) => return Err(error),
            };
            if current == *known {
                continue;
            }
            let root = known.root()?;
            if current.root().is_ok_and(|current| current != root) {
                standing.replaced.insert(user.clone());
                continue;
            }
            let earlier = Some((known, previous.state.created_at_ms));
            match Pins::historical(&current, &root, at_ms, earlier) {
                Ok(identity) => {
                    standing.members.insert(user.clone(), current);
                    standing.identities.insert(user.clone(), identity);
                }
                Err(error) if *user == credentials.user_id => return Err(error),
                Err(error) => {
                    tracing::warn!(%error, "the project keeps the last identity of a member whose devices are not current");
                }
            }
        }
        Ok(standing)
    }

    async fn is_speech_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        previous: Option<&VerifiedState>,
    ) -> Result<bool> {
        if previous.is_some_and(|p| p.state.no_recovery)
            || self.inner.projects.lock().await.hides(project) == Some(Hidden::Speech)
        {
            return Ok(true);
        }
        Ok(self.pinned_hidden(credentials, Hidden::Speech)? == Some(project))
    }

    async fn project_recipients(
        &self,
        credentials: &Credentials,
        project: Uuid,
        previous: Option<&VerifiedState>,
        standing: &Standing,
        lookups: &mut Lookups,
    ) -> Result<Vec<RecipientKey>> {
        let speech = self
            .is_speech_project(credentials, project, previous)
            .await?;
        let mut recipients = Vec::new();
        for (user, identity) in &standing.identities {
            if speech && user != &credentials.user_id {
                return Err(invalid("Speech settings cannot be shared."));
            }
            if standing.replaced.contains(user) {
                continue;
            }
            let keys = if let Some(keys) = lookups.keys.get(user) {
                keys.clone()
            } else {
                let keys: Vec<RecipientKey> = self
                    .inner
                    .http
                    .device(
                        Method::GET,
                        &format!("api/users/{user}/project-keys"),
                        credentials,
                        None,
                    )
                    .await?;
                lookups.keys.insert(user.clone(), keys.clone());
                keys
            };
            for key in keys {
                if key.user_id != *user {
                    return Err(invalid("A project key belongs to another user."));
                }
                if speech && identity::recovery::is_recovery_device(&key.device_id) {
                    continue;
                }
                let Some(device) = identity.devices.get(&key.device_id) else {
                    continue;
                };
                let public = identity::pins::decode(&key.public_key, PROJECT_PUBLIC_BYTES)?;
                if public.len() != PROJECT_PUBLIC_BYTES {
                    continue;
                }
                let preimage = project_key_proof(user, &key.device_id, &public)?;
                let signature = identity::pins::decode(&key.signature, 3309)?;
                ML_DSA_65
                    .verify_sig(&device.sig_public_key, &preimage, &signature)
                    .map_err(|_| invalid("The project recipient key is not authentic."))?;
                recipients.push(key);
            }
        }
        Ok(recipients)
    }

    fn wrap_project_state(
        credentials: &Credentials,
        state: &mut KeyState,
        recipients: &[RecipientKey],
        key: &Secret,
    ) -> Result<Value> {
        state.recipients = recipients
            .iter()
            .map(|recipient| {
                project_crypto::wrap(
                    state,
                    &recipient.user_id,
                    &recipient.device_id,
                    &identity::pins::decode(&recipient.public_key, PROJECT_PUBLIC_BYTES)?,
                    key,
                )
            })
            .collect::<Result<_>>()?;
        let (body, signature) =
            project_crypto::sign(project_crypto::STATE_DOMAIN, &credentials.keys, state)?;
        Ok(json!({"deviceId":credentials.keys.device_id,"body":body,"signature":signature}))
    }

    async fn initialize_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        owner: &str,
        participants: &[String],
    ) -> Result<()> {
        if owner != credentials.user_id {
            return Err(invalid(
                "The project owner needs to open this project once to prepare its conversation.",
            ));
        }
        let detail: Value = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/projects/{project}"),
                credentials,
                None,
            )
            .await?;
        let mut users = participants.to_vec();
        if users.is_empty() {
            for member in detail["members"]
                .as_array()
                .ok_or_else(|| invalid("Project members are missing."))?
            {
                users.push(wire::text(member, "userId")?.to_owned());
            }
        }
        let created = identity::now_ms();
        let mut standing = Standing {
            members: BTreeMap::new(),
            identities: BTreeMap::new(),
            replaced: BTreeSet::new(),
        };
        for user in users {
            let (bundle, identity) = self.trusted_member(credentials, &user).await?;
            standing.identities.insert(user.clone(), identity);
            standing.members.insert(user, bundle);
        }
        let speech = self.is_speech_project(credentials, project, None).await?;
        let recipients = self
            .project_recipients(
                credentials,
                project,
                None,
                &standing,
                &mut Lookups::default(),
            )
            .await?;
        let mut state = KeyState {
            project_id: project,
            owner_user_id: owner.to_owned(),
            author_id: credentials.user_id.clone(),
            device_id: credentials.keys.device_id.clone(),
            version: 1,
            epoch: 1,
            created_at_ms: created,
            previous_hash: String::new(),
            members: standing.members,
            recipients: Vec::new(),
            previous_key: None,
            no_recovery: speech,
        };
        let body = Self::wrap_project_state(
            credentials,
            &mut state,
            &recipients,
            &project_crypto::secret()?,
        )?;
        let result = self
            .inner
            .http
            .device::<Value>(
                Method::PUT,
                &format!("api/projects/{project}/keys"),
                credentials,
                Some(body),
            )
            .await;
        if !matches!(result, Err(Error::Backend { status: 409, .. })) {
            result?;
        }
        Ok(())
    }

    async fn project_anchor(
        &self,
        credentials: &Credentials,
        project: Uuid,
        cached: &CachedProject,
        owner: &str,
    ) -> Result<identity::pins::Root> {
        if let Some((_, first)) = cached.states.first_key_value() {
            return first
                .state
                .members
                .get(owner)
                .ok_or_else(|| invalid("Project owner identity is missing."))?
                .root();
        }
        if let Some(saved) = self
            .project_heads()?
            .1
            .get(&credentials.user_id)
            .and_then(|projects| projects.get(&project))
            .and_then(|head| head.owner_root)
        {
            return Ok(saved);
        }
        let pins = Arc::clone(&self.inner.state.lock().await.pins);
        let pinned = pins.lock().map_err(|_| Error::Closed)?.root(owner);
        match pinned {
            Some(pinned) => Ok(pinned),
            None => Ok(self.fetch_identity_with(credentials, owner).await?.root),
        }
    }

    async fn project_keys(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<CachedProject> {
        self.register_project_key(credentials).await?;
        let mut initialization_attempts = 0;
        let mut cached = self
            .inner
            .projects
            .lock()
            .await
            .projects
            .get(&project)
            .cloned()
            .unwrap_or_default();
        loop {
            let after = cached
                .states
                .last_key_value()
                .map_or(0, |(version, _)| *version);
            let history: KeyHistory = self
                .inner
                .http
                .device(
                    Method::GET,
                    &format!("api/projects/{project}/keys?afterVersion={after}"),
                    credentials,
                    None,
                )
                .await?;
            if history.version < after {
                return Err(invalid("The server returned an older project."));
            }
            if history.version == 0 {
                initialization_attempts += 1;
                if initialization_attempts > 3 {
                    return Err(Error::Text(text!(
                        "The project changed during setup. Open it again."
                    )));
                }
                let alone = self.inner.projects.lock().await.hides(project).is_some();
                let members = if alone {
                    std::slice::from_ref(&credentials.user_id)
                } else {
                    &history.members
                };
                self.initialize_project(credentials, project, &history.owner_user_id, members)
                    .await?;
                continue;
            }
            let anchor = self
                .project_anchor(credentials, project, &cached, &history.owner_user_id)
                .await?;
            if history.states.is_empty() && history.version > after {
                return Err(invalid("Project key history is incomplete."));
            }
            for signed in history.states {
                let verified = project_crypto::verify_state(
                    &signed,
                    project,
                    &history.owner_user_id,
                    &anchor,
                    cached.states.last_key_value().map(|(_, state)| state),
                )
                .map_err(|error| match error {
                    Error::Trust(_)
                        if cached.states.is_empty()
                            && history.owner_user_id == credentials.user_id =>
                    {
                        invalid(
                            "You made this project before you started fresh. Delete it and make a new project.",
                        )
                    }
                    error => error,
                })?;
                if let Ok(key) =
                    project_crypto::unwrap(&verified.state, &credentials.user_id, &credentials.keys)
                {
                    cached.keys.insert(verified.state.epoch, key);
                }
                cached.states.insert(signed.version, verified);
            }
            if cached
                .states
                .last_key_value()
                .is_some_and(|(version, _)| *version == history.version)
            {
                break;
            }
            if cached.states.len() > 16_384 {
                return Err(invalid("The project key history exceeds its limit."));
            }
        }
        self.remember_project(credentials, project, cached).await
    }

    fn project_heads(&self) -> Result<(std::path::PathBuf, Heads)> {
        let path = self.inner.config.data_root.join("network/room-heads.json");
        let heads = match std::fs::read(&path) {
            Ok(bytes) if bytes.len() <= 1024 * 1024 => serde_json::from_slice(&bytes)?,
            Ok(_) => return Err(invalid("Saved project history exceeds its limit.")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error.into()),
        };
        Ok((path, heads))
    }

    async fn remember_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        mut cached: CachedProject,
    ) -> Result<CachedProject> {
        let mut cache = self.inner.projects.lock().await;
        if cache.generation != credentials.generation {
            return Err(Error::Stale);
        }
        let current = cached
            .states
            .last_key_value()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1;
        if let Some(newer) = cache.projects.get(&project).filter(|kept| {
            kept.states
                .last_key_value()
                .is_some_and(|(version, _)| *version > current.state.version)
                && kept
                    .states
                    .get(&current.state.version)
                    .is_some_and(|state| state.hash == current.hash)
        }) {
            return Ok(newer.clone());
        }
        let (path, mut heads) = self.project_heads()?;
        let known = heads.entry(credentials.user_id.clone()).or_default();
        if known.get(&project).is_some_and(|head| {
            head.version > current.state.version
                || cached
                    .states
                    .get(&head.version)
                    .is_some_and(|state| state.hash != head.hash)
        }) {
            return Err(invalid("The project history changed unexpectedly."));
        }
        known.insert(
            project,
            Head {
                version: current.state.version,
                hash: current.hash.clone(),
                owner_root: cached
                    .states
                    .first_key_value()
                    .and_then(|(_, first)| first.state.members.get(&first.state.owner_user_id))
                    .and_then(|owner| owner.root().ok()),
            },
        );
        kodosi_os::fs::write_private(&path, &serde_json::to_vec(&heads)?)?;
        for state in cached.states.values().rev() {
            if state.state.previous_key.is_some()
                && let Some(current) = cached.keys.get(&state.state.epoch)
            {
                let previous = project_crypto::open_previous(&state.state, current)?;
                cached.keys.insert(state.state.epoch - 1, previous);
            }
        }
        if let Some(existing) = cache.projects.get(&project) {
            #[cfg(feature = "host")]
            {
                cached.issues_checked = cached.issues_checked.max(existing.issues_checked);
            }
            cached.members_checked = cached.members_checked.max(existing.members_checked);
        }
        cache.projects.insert(project, cached.clone());
        drop(cache);
        Ok(cached)
    }

    pub(super) async fn prepare_project_membership(
        &self,
        credentials: &Credentials,
        project: Uuid,
        add: Option<&str>,
        remove: Option<&str>,
    ) -> Result<Value> {
        let cached = self.project_keys(credentials, project).await?;
        self.next_project_state(
            credentials,
            project,
            &cached,
            add,
            remove,
            &mut Lookups::default(),
        )
        .await?
        .ok_or_else(|| invalid("The project membership did not change."))
    }

    pub(super) async fn apply_own_state(
        &self,
        credentials: &Credentials,
        project: Uuid,
        written: &Value,
    ) -> Result<()> {
        let body = wire::text(written, "body")?;
        let state: KeyState =
            serde_json::from_slice(&identity::pins::decode(body, 3 * 1024 * 1024)?)?;
        let mut cached = self
            .inner
            .projects
            .lock()
            .await
            .projects
            .get(&project)
            .cloned()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        let anchor = self
            .project_anchor(credentials, project, &cached, &state.owner_user_id)
            .await?;
        let verified = project_crypto::verify_state(
            &SignedState {
                version: state.version,
                body: body.to_owned(),
                signature: wire::text(written, "signature")?.to_owned(),
            },
            project,
            &state.owner_user_id,
            &anchor,
            cached.states.last_key_value().map(|(_, previous)| previous),
        )?;
        if let Ok(key) =
            project_crypto::unwrap(&verified.state, &credentials.user_id, &credentials.keys)
        {
            cached.keys.insert(verified.state.epoch, key);
        }
        cached.states.insert(state.version, verified);
        self.remember_project(credentials, project, cached).await?;
        Ok(())
    }

    async fn next_project_state(
        &self,
        credentials: &Credentials,
        project: Uuid,
        cached: &CachedProject,
        add: Option<&str>,
        remove: Option<&str>,
        lookups: &mut Lookups,
    ) -> Result<Option<Value>> {
        let previous = cached
            .states
            .last_key_value()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1;
        let prior_key = cached
            .keys
            .get(&previous.state.epoch)
            .ok_or_else(|| Error::Text(text!("Project keys are still arriving on this device.")))?;
        let created = identity::now_ms().max(previous.state.created_at_ms);
        let mut standing = self
            .project_standing(credentials, previous, created, lookups)
            .await?;
        let mut returned = false;
        if previous.state.owner_user_id == credentials.user_id {
            for user in standing.replaced.clone() {
                if remove == Some(user.as_str()) {
                    continue;
                }
                match self.trusted_member(credentials, &user).await {
                    Ok((bundle, identity)) => {
                        standing.identities.insert(user.clone(), identity);
                        standing.members.insert(user.clone(), bundle);
                        standing.replaced.remove(&user);
                        returned = true;
                    }
                    Err(error) if error.unanswered() => return Err(error),
                    Err(error) => {
                        tracing::info!(%error, "a project member with a new identity waits for the trust of the owner");
                    }
                }
            }
        }
        if let Some(user) = add {
            let (bundle, identity) = self.trusted_member(credentials, user).await?;
            standing.identities.insert(user.to_owned(), identity);
            standing.members.insert(user.to_owned(), bundle);
        }
        if let Some(user) = remove {
            standing.identities.remove(user);
            standing.members.remove(user);
        }
        let recipients = self
            .project_recipients(credentials, project, Some(previous), &standing, lookups)
            .await?;
        let old = previous
            .state
            .recipients
            .iter()
            .map(|r| (&r.user_id, &r.device_id))
            .collect::<BTreeSet<_>>();
        let new = recipients
            .iter()
            .map(|r| (&r.user_id, &r.device_id))
            .collect::<BTreeSet<_>>();
        let rotate = cached.key_maker_left();
        if add.is_none() && remove.is_none() && !returned && !rotate && old == new {
            return Ok(None);
        }
        let mut state = previous.state.clone();
        state.version += 1;
        state.previous_hash.clone_from(&previous.hash);
        state.author_id.clone_from(&credentials.user_id);
        state.device_id.clone_from(&credentials.keys.device_id);
        state.created_at_ms = created;
        state.members = standing.members;
        let key = if remove.is_some() || returned || rotate || old.difference(&new).next().is_some()
        {
            state.epoch += 1;
            let key = project_crypto::secret()?;
            state.previous_key = Some(project_crypto::seal_previous(
                project,
                state.epoch,
                &key,
                prior_key,
            )?);
            key
        } else {
            prior_key.clone()
        };
        Self::wrap_project_state(credentials, &mut state, &recipients, &key).map(Some)
    }

    async fn recover_owner_project_state(
        &self,
        credentials: &Credentials,
        cached: &CachedProject,
        lookups: &mut Lookups,
    ) -> Result<Option<Value>> {
        let previous = cached
            .states
            .last_key_value()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1;
        if previous.state.owner_user_id != credentials.user_id || previous.state.members.len() != 1
        {
            return Ok(None);
        }
        let created = identity::now_ms().max(previous.state.created_at_ms);
        let standing = self
            .project_standing(credentials, previous, created, lookups)
            .await?;
        let recipients = self
            .project_recipients(
                credentials,
                previous.state.project_id,
                Some(previous),
                &standing,
                lookups,
            )
            .await?;
        if recipients.is_empty() || !previous.state.can_start_fresh(&standing.identities) {
            return Ok(None);
        }
        let mut state = previous.state.clone();
        state.version += 1;
        state.epoch += 1;
        state.previous_hash.clone_from(&previous.hash);
        state.author_id.clone_from(&credentials.user_id);
        state.device_id.clone_from(&credentials.keys.device_id);
        state.created_at_ms = created;
        state.members = standing.members;
        state.previous_key = None;
        let key = project_crypto::secret()?;
        Self::wrap_project_state(credentials, &mut state, &recipients, &key).map(Some)
    }

    pub(super) async fn refresh_project_keys(
        &self,
        credentials: &Credentials,
        project: Uuid,
        force: bool,
        lookups: &mut Lookups,
    ) -> Result<()> {
        if !force && self.members_checked(credentials, project).await {
            self.ensure_project_keys(credentials, project, None).await?;
            if !self.inner.projects.lock().await.key_maker_left(project) {
                return Ok(());
            }
        }
        let mut attempts = 0;
        loop {
            let cached = self.project_keys(credentials, project).await?;
            let current = &cached
                .states
                .last_key_value()
                .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
                .1
                .state;
            if !current.members.contains_key(&credentials.user_id) {
                return Ok(());
            }
            let body = if cached.keys.contains_key(&current.epoch) {
                self.next_project_state(credentials, project, &cached, None, None, lookups)
                    .await?
            } else {
                self.recover_owner_project_state(credentials, &cached, lookups)
                    .await?
            };
            let Some(body) = body else {
                if cached.keys.contains_key(&current.epoch) {
                    self.mark_members_checked(credentials, project).await;
                }
                return Ok(());
            };
            let stored = self
                .inner
                .http
                .device::<Value>(
                    Method::PUT,
                    &format!("api/projects/{project}/keys"),
                    credentials,
                    Some(body),
                )
                .await;
            attempts += 1;
            match stored {
                Err(Error::Backend { status: 409, .. }) if attempts < 3 => {}
                Err(error) => return Err(error),
                Ok(_) => {
                    self.project_keys(credentials, project).await?;
                    self.mark_members_checked(credentials, project).await;
                    return Ok(());
                }
            }
        }
    }

    async fn members_checked(&self, credentials: &Credentials, project: Uuid) -> bool {
        let cache = self.inner.projects.lock().await;
        cache.generation == credentials.generation
            && cache
                .projects
                .get(&project)
                .and_then(|cached| cached.members_checked)
                .is_some_and(|checked| checked.elapsed() < MEMBER_CHECK)
    }

    async fn mark_members_checked(&self, credentials: &Credentials, project: Uuid) {
        let mut cache = self.inner.projects.lock().await;
        if cache.generation == credentials.generation
            && let Some(cached) = cache.projects.get_mut(&project)
        {
            cached.members_checked = Some(tokio::time::Instant::now());
        }
    }

    async fn ensure_project_keys(
        &self,
        credentials: &Credentials,
        project: Uuid,
        version: Option<u64>,
    ) -> Result<()> {
        {
            let cache = self.inner.projects.lock().await;
            if cache.generation == credentials.generation
                && cache.registered.as_ref() == Some(&credentials.keys.device_id)
                && let Some(cached) = cache.projects.get(&project)
                && let Some((&latest, _)) = cached.states.last_key_value()
                && version.is_none_or(|version| latest >= version)
            {
                return Ok(());
            }
        }
        self.project_keys(credentials, project).await.map(|_| ())
    }

    pub(super) async fn project_history(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<String> {
        self.project_keys(credentials, project)
            .await?
            .states
            .last_key_value()
            .map(|(_, newest)| newest.hash.clone())
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))
    }

    #[cfg(feature = "host")]
    pub(super) async fn project_holds(
        &self,
        credentials: &Credentials,
        project: Uuid,
        hash: &str,
    ) -> Result<bool> {
        Ok(self
            .project_keys(credentials, project)
            .await?
            .states
            .values()
            .any(|state| state.hash == hash))
    }

    pub(crate) async fn verified_members(&self, project: Uuid) -> Result<Option<BTreeSet<String>>> {
        let credentials = self.credentials()?;
        Ok(self
            .project_keys(&credentials, project)
            .await?
            .states
            .last_key_value()
            .map(|(_, newest)| &newest.state.members)
            .filter(|members| members.contains_key(&credentials.user_id))
            .map(|members| members.keys().cloned().collect()))
    }

    pub(crate) async fn project_identity(
        &self,
        credentials: &Credentials,
        project: Uuid,
        user: &str,
    ) -> Result<VerifiedIdentity> {
        let cached = self.project_keys(credentials, project).await?;
        let state = &cached
            .states
            .last_key_value()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1
            .state;
        if !state.members.contains_key(&credentials.user_id) {
            return Err(invalid("This device's person is no longer in the project."));
        }
        let anchor = state
            .members
            .get(user)
            .ok_or_else(|| Error::Text(text!("This person is no longer in the project.")))?
            .root()?;
        if user != credentials.user_id {
            let friend = self.fetch_identity_with(credentials, user).await?;
            if friend.root != anchor {
                return Err(Error::Trust(text!(
                    "This friend has a new identity. Trust it in Friends before you share or connect."
                )));
            }
            return Ok(friend);
        }
        let bundle = self.member_bundle(credentials, user).await?;
        self.verify_bundle(&bundle, Some(anchor)).await
    }

    fn project_payload(cached: &CachedProject, project: Uuid, item: &Item) -> Result<Payload> {
        Self::read_project_payload(cached, project, item, crate::protocol::PROJECT_ITEM_BYTES)
    }

    fn verify_project_content<'a>(
        cached: &'a CachedProject,
        project: Uuid,
        item: &Item,
        limit: usize,
    ) -> Result<(&'a VerifiedState, project_crypto::Content, usize)> {
        let bytes = identity::pins::decode(&item.body, limit)?;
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
        let state = cached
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

    fn read_project_payload(
        cached: &CachedProject,
        project: Uuid,
        item: &Item,
        limit: usize,
    ) -> Result<Payload> {
        let (_, content, len) = Self::verify_project_content(cached, project, item, limit)?;
        let key = cached
            .keys
            .get(&content.epoch)
            .ok_or_else(|| Error::Text(text!("Project history keys are still arriving.")))?;
        Ok(serde_json::from_slice(&content.decrypt(key, len)?)?)
    }

    async fn read_page(
        &self,
        credentials: &Credentials,
        project: Uuid,
        query: &str,
    ) -> Result<ContentPage> {
        let page: ContentPage = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/projects/{project}/content?{query}"),
                credentials,
                None,
            )
            .await?;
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

    async fn load_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        replacing: Option<u64>,
    ) -> Result<bool> {
        let (messages, tasks, repositories) = tokio::try_join!(
            self.load_kind(credentials, project, "message"),
            self.load_kind(credentials, project, "task"),
            self.load_kind(credentials, project, "repository"),
        )?;
        self.inner.projects.lock().await.install_pages(
            credentials,
            project,
            replacing,
            [(true, messages), (false, tasks), (false, repositories)],
        )
    }

    async fn sync_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        wanted: Option<u64>,
    ) -> Result<bool> {
        self.ensure_project_keys(credentials, project, None).await?;
        let mut changed = false;
        loop {
            let known = self
                .inner
                .projects
                .lock()
                .await
                .sequence(credentials, project)?;
            let Some(after) = known else {
                if self.load_project(credentials, project, None).await? {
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
            if page.sequence < after {
                if self.load_project(credentials, project, Some(after)).await? {
                    return Ok(true);
                }
                continue;
            }
            let next = page.read_through(after)?;
            let mut cache = self.inner.projects.lock().await;
            if cache.sequence(credentials, project)? != known {
                continue;
            }
            let cleared = cache.merge(credentials, project, &page, next)?;
            changed |= cleared || !page.items.is_empty();
            if !page.has_more {
                return Ok(changed);
            }
        }
    }

    async fn show_project(&self, credentials: &Credentials, project: Uuid) -> Result<Snapshot> {
        self.inner.projects.lock().await.show(credentials, project)
    }

    async fn project_view(&self, credentials: &Credentials, project: Uuid) -> Result<Snapshot> {
        self.inner.projects.lock().await.view(credentials, project)
    }

    async fn older_messages(
        &self,
        credentials: &Credentials,
        project: Uuid,
        before: u64,
    ) -> Result<Snapshot> {
        let page = self
            .read_page(
                credentials,
                project,
                &format!("kind=message&limit={SHOWN_MESSAGES}&before={before}"),
            )
            .await?;
        let mut older = Content::default();
        let mut cache = self.inner.projects.lock().await;
        cache.decrypt(credentials, project, &mut older, &page.items)?;
        cache.remember_older(project, &older);
        drop(cache);
        let mut view = self.project_view(credentials, project).await?;
        view.messages = older.messages.into_values().collect();
        view.has_older = page.has_more;
        view.history_trimmed |= page.history_trimmed;
        Ok(view)
    }

    pub(super) fn listed_projects(catalog: &Value) -> Result<(BTreeSet<Uuid>, bool)> {
        let mut listed = BTreeSet::new();
        for project in catalog["projects"].as_array().into_iter().flatten() {
            listed.insert(wire::id(project, "id")?);
        }
        Ok((listed, catalog["projectsTruncated"] != true))
    }

    async fn forget_project(&self, project: Uuid) {
        let mut cache = self.inner.projects.lock().await;
        cache.projects.remove(&project);
        cache.contents.remove(&project);
        cache
            .hidden
            .retain(|kind, kept| *kind == Hidden::Speech || *kept != project);
    }

    async fn forget_hidden_project(&self, project: Uuid) {
        let mut cache = self.inner.projects.lock().await;
        cache.projects.remove(&project);
        cache.contents.remove(&project);
        cache.hidden.retain(|_, kept| *kept != project);
    }

    pub(super) async fn refresh_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        wanted: Option<u64>,
        force: bool,
        lookups: &mut Lookups,
    ) -> Result<Option<Value>> {
        let hidden = self.inner.projects.lock().await.hides(project).or_else(|| {
            (self
                .pinned_hidden(credentials, Hidden::Speech)
                .ok()
                .flatten()
                == Some(project))
            .then_some(Hidden::Speech)
        });
        if let Some(hidden) = hidden {
            return self
                .refresh_hidden(credentials, project, hidden, wanted, force, lookups)
                .await;
        }
        let refreshed = async {
            self.refresh_project_keys(credentials, project, force, lookups)
                .await?;
            self.sync_project(credentials, project, wanted).await
        }
        .await;
        match refreshed {
            Ok(changed) if changed || force => Ok(Some(
                json!({"type":"project.snapshot","content":self.show_project(credentials, project).await?}),
            )),
            Ok(_) => Ok(None),
            Err(Error::Backend {
                status: 403 | 404, ..
            }) => {
                self.forget_project(project).await;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    async fn project_write(
        &self,
        credentials: &Credentials,
        project: Uuid,
        id: Uuid,
        kind: &str,
        expected: u64,
        payload: &Payload,
    ) -> Result<u64> {
        self.ensure_project_keys(credentials, project, None).await?;
        let mut key = self.writing_key(credentials, project).await?;
        let mut written = self
            .put_project_item(credentials, project, id, kind, expected, payload, &key)
            .await;
        if matches!(written, Err(Error::Backend { status: 409, .. })) {
            self.project_keys(credentials, project).await?;
            let newer = self.writing_key(credentials, project).await?;
            if newer.0 > key.0 {
                key = newer;
                written = self
                    .put_project_item(credentials, project, id, kind, expected, payload, &key)
                    .await;
            }
        }
        let item = written?;
        self.inner
            .projects
            .lock()
            .await
            .absorb(credentials, project, &item);
        Ok(item.sequence)
    }

    async fn writing_key(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<(u64, u64, Secret)> {
        if self.inner.projects.lock().await.key_maker_left(project) {
            self.refresh_project_keys(credentials, project, true, &mut Lookups::default())
                .await?;
        }
        self.inner
            .projects
            .lock()
            .await
            .writing_key(credentials, project)
    }

    async fn put_project_item(
        &self,
        credentials: &Credentials,
        project: Uuid,
        id: Uuid,
        kind: &str,
        expected: u64,
        payload: &Payload,
        (version, epoch, key): &(u64, u64, Secret),
    ) -> Result<Item> {
        let mut content = project_crypto::Content {
            project_id: project,
            id,
            kind: kind.into(),
            version: expected + 1,
            key_version: *version,
            epoch: *epoch,
            author_id: credentials.user_id.clone(),
            device_id: credentials.keys.device_id.clone(),
            nonce: String::new(),
            ciphertext: String::new(),
        };
        if matches!(payload, Payload::Speech { .. }) {
            self.inner
                .projects
                .lock()
                .await
                .check_speech(credentials, project)?;
        }
        content.encrypt(key, &Zeroizing::new(serde_json::to_vec(payload)?))?;
        let (body, signature) =
            project_crypto::sign(project_crypto::CONTENT_DOMAIN, &credentials.keys, &content)?;
        let mut request =
            json!({"expectedVersion": expected, "deviceId": credentials.keys.device_id});
        request["body"] = Value::String(body);
        request["signature"] = Value::String(signature);
        self.inner
            .http
            .device(
                Method::PUT,
                &format!("api/projects/{project}/content/{id}"),
                credentials,
                Some(request),
            )
            .await
    }

    pub(super) async fn act_in_project(&self, args: &Value) -> Result<Vec<Value>> {
        let credentials = self.credentials()?;
        let project = wire::id(args, "projectId")?;
        let request = wire::text(args, "requestId")?;
        let action: Action = serde_json::from_value(args["action"].clone())?;
        self.refresh_project_keys(&credentials, project, false, &mut Lookups::default())
            .await?;
        let before = match action {
            Action::Read { before } => before,
            _ => None,
        };
        let refreshed = if !matches!(action, Action::Post { .. })
            || self
                .inner
                .projects
                .lock()
                .await
                .sequence(&credentials, project)?
                .is_none()
        {
            self.sync_project(&credentials, project, None).await?
        } else {
            false
        };
        let snapshot = self.project_view(&credentials, project).await?;
        let mut written = None;
        if cfg!(feature = "host") && matches!(action, Action::Read { before: None }) {
            self.spawn_linked_issues_sync(&credentials, project, &snapshot)
                .await;
        }
        let name = self.identity().map_or_else(
            || credentials.user_id.clone(),
            |identity| identity.display_name,
        );
        let mut item_id = None;
        match action {
            Action::Read { .. } => {}
            Action::Post {
                text,
                terminal_id,
                agent,
            } => {
                let id =
                    Uuid::parse_str(request).map_err(|_| invalid("Invalid message identity."))?;
                written = Some(
                    self.project_write(
                        &credentials,
                        project,
                        id,
                        "message",
                        0,
                        &Payload::Message {
                            text,
                            terminal_id,
                            agent,
                            author_name: name,
                        },
                    )
                    .await?,
                );
                item_id = Some(id.to_string());
            }
            Action::DeleteMessage { message_id } => {
                let id = Uuid::parse_str(&message_id)
                    .map_err(|_| invalid("Invalid message identity."))?;
                let kept =
                    self.inner
                        .projects
                        .lock()
                        .await
                        .message(&credentials, project, &message_id)?;
                if !kept.as_ref().is_some_and(|message| message.deleted) {
                    let agent = kept.and_then(|message| message.agent);
                    written = Some(
                        self.project_write(
                            &credentials,
                            project,
                            id,
                            "message",
                            1,
                            &Payload::DeletedMessage { agent },
                        )
                        .await?,
                    );
                }
                item_id = Some(message_id);
            }
            Action::ClearConversation => {
                let position = self
                    .inner
                    .projects
                    .lock()
                    .await
                    .sequence(&credentials, project)?
                    .unwrap_or_default();
                let _cleared: Value = self
                    .inner
                    .http
                    .device(
                        Method::PUT,
                        &format!("api/projects/{project}/cleared"),
                        &credentials,
                        Some(json!({"position":position})),
                    )
                    .await?;
                self.sync_project(&credentials, project, None).await?;
            }
            Action::CreateTask {
                title,
                description,
                mut repository_ids,
                terminal_id,
                issue_repository_id,
            } => {
                let id = Uuid::parse_str(request).map_err(|_| invalid("Invalid task identity."))?;
                let created = match &issue_repository_id {
                    Some(repository_id) => {
                        let repository = snapshot
                            .repositories
                            .iter()
                            .find(|repo| &repo.id == repository_id)
                            .ok_or_else(|| Error::Text(text!("This repository is unavailable.")))?;
                        if !repository_ids.contains(repository_id) {
                            repository_ids.insert(0, repository_id.clone());
                        }
                        Some((
                            repository,
                            projects::providers::create_issue(
                                &self.inner.http.client,
                                repository,
                                &title,
                                &description,
                            )
                            .await?,
                        ))
                    }
                    None => None,
                };
                let mut task = projects::Task {
                    id: id.to_string(),
                    version: 1,
                    title,
                    description,
                    closed: false,
                    assigned_to: None,
                    assigned_name: None,
                    terminal_id,
                    repository_ids,
                    note: None,
                    issue: None,
                };
                if let Some((repository, issue)) = created {
                    Self::apply_linked_issue(&mut task, repository, issue);
                }
                written = Some(
                    self.project_write(
                        &credentials,
                        project,
                        id,
                        "task",
                        0,
                        &Payload::Task { task },
                    )
                    .await?,
                );
                item_id = Some(id.to_string());
            }
            Action::UpdateTask {
                task_id,
                change,
                note,
                terminal_id,
            } => {
                let mut task = snapshot
                    .tasks
                    .iter()
                    .find(|task| task.id == task_id)
                    .cloned()
                    .ok_or_else(|| Error::Text(text!("This task is unavailable.")))?;
                match change {
                    projects::TaskChange::Claim => {
                        let live = |id: &str| {
                            Uuid::parse_str(id).is_ok_and(|id| {
                                self.inner
                                    .sessions
                                    .lock()
                                    .is_ok_and(|sessions| sessions.contains_key(&id))
                            })
                        };
                        task.claim(&credentials.user_id, name, terminal_id, live)
                            .map_err(Error::Text)?;
                    }
                    projects::TaskChange::Release => {
                        task.assigned_to = None;
                        task.assigned_name = None;
                        task.terminal_id = None;
                    }
                    projects::TaskChange::Close => task.closed = true,
                    projects::TaskChange::Reopen => task.closed = false,
                }
                if let Some(note) = note {
                    task.note = Some(note);
                }
                self.update_linked_issue(&snapshot.repositories, &mut task, change)
                    .await?;
                let id =
                    Uuid::parse_str(&task_id).map_err(|_| invalid("Invalid task identity."))?;
                written = Some(
                    self.project_write(
                        &credentials,
                        project,
                        id,
                        "task",
                        task.version,
                        &Payload::Task { task },
                    )
                    .await?,
                );
                item_id = Some(task_id);
            }
            Action::AddRepository { url, provider } => {
                let mut repository = projects::providers::repository(&url, provider.as_deref())?;
                if let Some(existing) = snapshot
                    .repositories
                    .iter()
                    .find(|existing| existing.url.eq_ignore_ascii_case(&repository.url))
                {
                    item_id = Some(existing.id.clone());
                } else {
                    let id = Uuid::parse_str(request)
                        .map_err(|_| invalid("Invalid repository identity."))?;
                    repository.id = id.to_string();
                    written = Some(
                        self.project_write(
                            &credentials,
                            project,
                            id,
                            "repository",
                            0,
                            &Payload::Repository { repository },
                        )
                        .await?,
                    );
                    item_id = Some(id.to_string());
                }
            }
            Action::Issues { repository_id } => {
                let repository = snapshot
                    .repositories
                    .iter()
                    .find(|repo| repo.id == repository_id)
                    .ok_or_else(|| Error::Text(text!("This repository is unavailable.")))?;
                let issues =
                    projects::providers::issues(&self.inner.http.client, repository, None).await?;
                return Ok(vec![
                    json!({"type":"project.result","requestId":request,"operation":"project.act","projectId":project,"action":args["action"]["type"],"repositoryId":repository_id,"issues":issues}),
                ]);
            }
            Action::ImportIssue {
                repository_id,
                number,
            } => {
                let repository = snapshot
                    .repositories
                    .iter()
                    .find(|repo| repo.id == repository_id)
                    .ok_or_else(|| Error::Text(text!("This repository is unavailable.")))?;
                let issue =
                    projects::providers::issues(&self.inner.http.client, repository, Some(number))
                        .await?
                        .into_iter()
                        .next()
                        .ok_or_else(|| Error::Text(text!("This issue is unavailable.")))?;
                if let Some(existing) = snapshot.tasks.iter().find(|task| {
                    task.issue
                        .as_ref()
                        .is_some_and(|linked| linked.url == issue.url)
                }) {
                    item_id = Some(existing.id.clone());
                } else {
                    let id =
                        Uuid::parse_str(request).map_err(|_| invalid("Invalid task identity."))?;
                    let mut task = projects::Task {
                        id: id.to_string(),
                        version: 1,
                        title: issue.title.clone(),
                        description: issue.body.clone(),
                        closed: issue.closed,
                        assigned_to: None,
                        assigned_name: None,
                        terminal_id: None,
                        repository_ids: vec![repository_id],
                        note: None,
                        issue: None,
                    };
                    Self::apply_linked_issue(&mut task, repository, issue);
                    written = Some(
                        self.project_write(
                            &credentials,
                            project,
                            id,
                            "task",
                            0,
                            &Payload::Task { task },
                        )
                        .await?,
                    );
                    item_id = Some(id.to_string());
                }
            }
        }
        if let Some(sequence) = written {
            self.sync_project(&credentials, project, Some(sequence))
                .await?;
        }
        let mut answer = json!({"type":"project.result","requestId":request,"operation":"project.act","projectId":project,"itemId":item_id,"action":args["action"]["type"]});
        let mut events = Vec::new();
        if before.is_none() || refreshed {
            events.push(json!({"type":"project.snapshot","content":self.show_project(&credentials, project).await?}));
        }
        if let Some(before) = before {
            let page = self.older_messages(&credentials, project, before).await;
            if page.is_err()
                && let Some(snapshot) = events.pop()
            {
                self.emit_for(
                    credentials.generation,
                    Some(credentials.user_id.clone()),
                    snapshot,
                );
            }
            answer["content"] = serde_json::to_value(page?)?;
        }
        events.push(answer);
        Ok(events)
    }

    #[cfg(feature = "host")]
    async fn spawn_linked_issues_sync(
        &self,
        credentials: &Credentials,
        project: Uuid,
        snapshot: &Snapshot,
    ) {
        let linked_tasks: Vec<(projects::Task, projects::Repository)> = snapshot
            .tasks
            .iter()
            .filter_map(|task| {
                let linked = task.issue.as_ref()?;
                let repository = snapshot
                    .repositories
                    .iter()
                    .find(|repo| repo.id == linked.repository_id)?
                    .clone();
                Some((task.clone(), repository))
            })
            .collect();
        if linked_tasks.is_empty() {
            return;
        }
        {
            let mut cache = self.inner.projects.lock().await;
            let Some(cached) = cache.projects.get_mut(&project) else {
                return;
            };
            if cached
                .issues_checked
                .is_some_and(|checked| checked.elapsed() < Duration::from_secs(30))
            {
                return;
            }
            cached.issues_checked = Some(tokio::time::Instant::now());
        }
        let this = self.clone();
        let credentials = credentials.clone();
        tokio::spawn(async move {
            let cancel = credentials.cancel.clone();
            let _ = cancel
                .run_until_cancelled(async move {
                    let updates = this.fetch_linked_issue_updates(linked_tasks).await;
                    if updates.is_empty() {
                        return;
                    }
                    let _operation = this.inner.operations.read().await;
                    if this.check_credentials(&credentials).is_err() {
                        return;
                    }
                    let Ok(Some(written)) = this
                        .write_linked_issue_updates(&credentials, project, updates)
                        .await
                    else {
                        return;
                    };
                    if this
                        .sync_project(&credentials, project, Some(written))
                        .await
                        .is_ok()
                        && let Ok(view) = this.show_project(&credentials, project).await
                    {
                        this.emit_for(
                            credentials.generation,
                            Some(credentials.user_id.clone()),
                            json!({"type":"project.snapshot","content":view}),
                        );
                    }
                })
                .await;
        });
    }

    #[cfg(not(feature = "host"))]
    async fn spawn_linked_issues_sync(&self, _: &Credentials, _: Uuid, _: &Snapshot) {}

    #[cfg(feature = "host")]
    async fn fetch_linked_issue_updates(
        &self,
        linked_tasks: Vec<(projects::Task, projects::Repository)>,
    ) -> Vec<(projects::Task, projects::Repository, projects::Issue)> {
        use futures_util::stream::{self, StreamExt as _};

        let mut tokens: BTreeMap<(String, String), Option<Arc<Zeroizing<String>>>> =
            BTreeMap::new();
        for (_, repository) in &linked_tasks {
            let Some(origin) = repo_origin(repository) else {
                continue;
            };
            let key = (repository.provider.clone(), origin);
            if !tokens.contains_key(&key) {
                let auth = projects::providers::token_for(repository)
                    .await
                    .ok()
                    .flatten()
                    .map(Arc::new);
                tokens.insert(key, auth);
            }
        }
        let client = self.inner.http.client.clone();
        let fetched: Vec<_> = stream::iter(linked_tasks.into_iter().map(|(task, repository)| {
            let auth = repo_origin(&repository)
                .and_then(|origin| tokens.get(&(repository.provider.clone(), origin)))
                .cloned()
                .flatten();
            let client = client.clone();
            async move {
                let number = task.issue.as_ref().map(|linked| linked.number);
                let latest = match projects::providers::issues_with_token(
                    &client,
                    &repository,
                    number,
                    auth.as_deref().map(|value| value.as_str()),
                )
                .await
                {
                    Ok(mut issues) if !issues.is_empty() => Some(issues.remove(0)),
                    Ok(_) => None,
                    Err(error) => {
                        tracing::debug!(%error, "linked issue refresh will retry");
                        None
                    }
                };
                (task, repository, latest)
            }
        }))
        .buffer_unordered(4)
        .collect()
        .await;
        fetched
            .into_iter()
            .filter_map(|(task, repository, latest)| {
                let latest = latest?;
                (task.issue.as_ref() != Some(&latest)).then_some((task, repository, latest))
            })
            .collect()
    }

    #[cfg(feature = "host")]
    async fn write_linked_issue_updates(
        &self,
        credentials: &Credentials,
        project: Uuid,
        updates: Vec<(projects::Task, projects::Repository, projects::Issue)>,
    ) -> Result<Option<u64>> {
        let mut written = None;
        for (mut task, repository, latest) in updates {
            Self::apply_linked_issue(&mut task, &repository, latest);
            let id = Uuid::parse_str(&task.id).map_err(|_| invalid("Invalid task identity."))?;
            match self
                .project_write(
                    credentials,
                    project,
                    id,
                    "task",
                    task.version,
                    &Payload::Task { task: task.clone() },
                )
                .await
            {
                Ok(sequence) => {
                    written = written.max(Some(sequence));
                }
                Err(Error::Backend { status: 409, .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(written)
    }

    fn apply_linked_issue(
        task: &mut projects::Task,
        repository: &projects::Repository,
        issue: projects::Issue,
    ) {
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

    async fn update_linked_issue(
        &self,
        repositories: &[projects::Repository],
        task: &mut projects::Task,
        change: projects::TaskChange,
    ) -> Result<()> {
        if let Some(issue) = &task.issue {
            let repository = repositories
                .iter()
                .find(|repo| repo.id == issue.repository_id)
                .ok_or_else(|| Error::Text(text!("The task's repository is unavailable.")))?;
            let updated = projects::providers::update_issue(
                &self.inner.http.client,
                repository,
                issue.number,
                change,
            )
            .await?;
            Self::apply_linked_issue(task, repository, updated);
        }
        Ok(())
    }

    pub(super) async fn projects_to_refresh(
        &self,
        listed: BTreeSet<Uuid>,
        scope: Option<&BTreeSet<Uuid>>,
    ) -> BTreeSet<Uuid> {
        let mut projects = listed;
        {
            let cache = self.inner.projects.lock().await;
            projects.extend(cache.projects.keys().copied());
            projects.extend(cache.hidden.values().copied());
        }
        if let Some(scope) = scope {
            projects.retain(|project| scope.contains(project));
        }
        projects
    }

    pub(super) async fn drop_recovery_project_key(&self, credentials: &Credentials) {
        if credentials.enrolled
            && credentials.keys.recovery().is_some()
            && let Err(error) = self.keep_recovery_project_key(credentials, None).await
        {
            tracing::debug!(%error, "the recovery project key stays until the next project refresh");
        }
    }
}

#[cfg(feature = "host")]
fn repo_origin(repository: &projects::Repository) -> Option<String> {
    reqwest::Url::parse(&repository.url)
        .ok()
        .map(|url| url.origin().ascii_serialization())
}
