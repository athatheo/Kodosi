use std::{collections::BTreeMap, path::PathBuf};

use super::{
    BackendClient, Credentials, Error, Lookups, Method, ProjectCache, Result, Uuid, Value, invalid,
    json,
};

const PINS_LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Hidden {
    Dosi,
    Notes,
    Speech,
}

impl Hidden {
    const ALL: [Self; 3] = [Self::Dosi, Self::Notes, Self::Speech];

    const fn field(self) -> &'static str {
        match self {
            Self::Dosi => "dosi",
            Self::Notes => "notes",
            Self::Speech => "speech",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Dosi => "Dosi",
            Self::Notes => "Notes",
            Self::Speech => "Speech",
        }
    }

    const fn pins(self) -> &'static str {
        match self {
            Self::Dosi => "network/dosi-rooms.json",
            Self::Notes => "network/notes-projects.json",
            Self::Speech => "network/speech-projects.json",
        }
    }

    const fn notice(self) -> &'static str {
        match self {
            Self::Dosi => "network.dosi",
            Self::Notes => "network.notes",
            Self::Speech => "network.speech",
        }
    }

    const fn whose(self) -> &'static str {
        match self {
            Self::Dosi => "Dosi",
            Self::Notes => "your notes",
            Self::Speech => "your speech settings",
        }
    }

    fn unlisted(self) -> Error {
        match self {
            Self::Dosi => Error::Text(text!("Dosi's conversation is missing.")),
            Self::Notes => invalid("The server has your notes but does not list them."),
            Self::Speech => invalid("The server has your speech settings but does not list them."),
        }
    }
}

impl ProjectCache {
    pub(super) fn hides(&self, project: Uuid) -> Option<Hidden> {
        self.hidden
            .iter()
            .find(|(_, kept)| **kept == project)
            .map(|(hidden, _)| *hidden)
    }

    pub(super) fn alone(
        &self,
        credentials: &Credentials,
        project: Uuid,
        hidden: Hidden,
    ) -> Result<()> {
        self.current(credentials)?;
        let state = &self
            .projects
            .get(&project)
            .and_then(|cached| cached.states.last_key_value())
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1
            .state;
        (state.owner_user_id == credentials.user_id
            && state.members.keys().eq([&credentials.user_id]))
        .ok_or_else(|| {
            invalid(format!(
                "The server offered {} a project that is not yours alone.",
                hidden.whose()
            ))
        })
    }
}

impl BackendClient {
    pub(super) fn enrolled_credentials(&self, account: Uuid) -> Result<Credentials> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        if credentials.user_id != account.to_string() {
            return Err(Error::Stale);
        }
        Ok(credentials)
    }

    async fn listed_hidden(
        &self,
        credentials: &Credentials,
        hidden: Hidden,
    ) -> Result<Option<Uuid>> {
        let list: Value = self
            .inner
            .http
            .device(Method::GET, "api/projects", credentials, None)
            .await?;
        list.get(hidden.field())
            .and_then(Value::as_str)
            .map(|project| {
                Uuid::parse_str(project).map_err(|_| invalid("Invalid project identity."))
            })
            .transpose()
    }

    async fn hidden_project(&self, credentials: &Credentials, hidden: Hidden) -> Result<Uuid> {
        {
            let cache = self.inner.projects.lock().await;
            cache.current(credentials)?;
            if let Some(project) = cache.hidden.get(&hidden) {
                return Ok(*project);
            }
        }
        let project = if let Some(project) = self.pinned_hidden(credentials, hidden)? {
            project
        } else if let Some(project) = self.listed_hidden(credentials, hidden).await? {
            project
        } else {
            self.make_hidden(credentials, hidden).await?
        };
        let mut cache = self.inner.projects.lock().await;
        cache.current(credentials)?;
        cache.hidden.insert(hidden, project);
        drop(cache);
        Ok(project)
    }

    pub(super) async fn own_hidden(
        &self,
        credentials: &Credentials,
        hidden: Hidden,
    ) -> Result<Uuid> {
        let project = self.hidden_project(credentials, hidden).await?;
        let owned = async {
            self.refresh_project_keys(credentials, project, false, &mut Lookups::default())
                .await?;
            self.inner
                .projects
                .lock()
                .await
                .alone(credentials, project, hidden)?;
            self.pin_hidden(credentials, hidden, Some(project))
        }
        .await;
        self.hidden_kept(credentials, hidden, project, owned)
            .await
            .map(|()| project)
    }

    fn projects_kept(&self, file: &str) -> Result<(PathBuf, BTreeMap<String, Uuid>)> {
        let path = self.inner.config.data_root.join(file);
        let kept = match std::fs::read(&path) {
            Ok(bytes) if bytes.len() <= PINS_LIMIT => serde_json::from_slice(&bytes)?,
            Ok(_) => return Err(invalid(format!("{file} exceeds its limit."))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error.into()),
        };
        Ok((path, kept))
    }

    pub(super) fn project_kept(
        &self,
        file: &str,
        credentials: &Credentials,
    ) -> Result<Option<Uuid>> {
        Ok(self
            .projects_kept(file)?
            .1
            .get(&credentials.user_id)
            .copied())
    }

    pub(super) fn keep_project(
        &self,
        file: &str,
        credentials: &Credentials,
        project: Option<Uuid>,
    ) -> Result<()> {
        let (path, mut kept) = self.projects_kept(file)?;
        let user = credentials.user_id.clone();
        let changed = match project {
            Some(project) => kept.insert(user, project) != Some(project),
            None => kept.remove(&user).is_some(),
        };
        if changed {
            kodosi_os::fs::write_private(&path, &serde_json::to_vec(&kept)?)?;
        }
        Ok(())
    }

    pub(super) fn pinned_hidden(
        &self,
        credentials: &Credentials,
        hidden: Hidden,
    ) -> Result<Option<Uuid>> {
        self.project_kept(hidden.pins(), credentials)
    }

    pub(super) fn pin_hidden(
        &self,
        credentials: &Credentials,
        hidden: Hidden,
        project: Option<Uuid>,
    ) -> Result<()> {
        self.keep_project(hidden.pins(), credentials, project)
    }

    async fn make_hidden(&self, credentials: &Credentials, hidden: Hidden) -> Result<Uuid> {
        let id = Uuid::now_v7();
        let mut project = json!({"id":id,"name":hidden.name()});
        project[hidden.field()] = json!(true);
        let created = self
            .inner
            .http
            .device::<Value>(Method::POST, "api/projects", credentials, Some(project))
            .await;
        match created {
            Ok(_) => Ok(id),
            Err(Error::Backend { status: 409, .. }) => self
                .listed_hidden(credentials, hidden)
                .await?
                .ok_or_else(|| hidden.unlisted()),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn hidden_kept<T>(
        &self,
        credentials: &Credentials,
        hidden: Hidden,
        project: Uuid,
        result: Result<T>,
    ) -> Result<T> {
        if matches!(
            result,
            Err(Error::Backend {
                status: 403,
                limit: None,
                ..
            } | Error::Backend { status: 404, .. })
        ) {
            self.forget_hidden_project(project).await;
            let current = self
                .inner
                .projects
                .lock()
                .await
                .current(credentials)
                .is_ok();
            if current
                && self.pinned_hidden(credentials, hidden).ok().flatten() == Some(project)
                && let Err(error) = self.pin_hidden(credentials, hidden, None)
            {
                tracing::warn!(%error, of = hidden.whose(), "a hidden project that is gone was not forgotten");
            }
        }
        result
    }

    pub(in super::super) async fn learn_hidden(
        &self,
        credentials: &Credentials,
        catalog: &mut Value,
    ) {
        let mut found = Vec::new();
        for hidden in Hidden::ALL {
            let listed = catalog
                .as_object_mut()
                .and_then(|fields| fields.remove(hidden.field()))
                .and_then(|project| {
                    project
                        .as_str()
                        .and_then(|project| Uuid::parse_str(project).ok())
                });
            match self.pinned_hidden(credentials, hidden) {
                Ok(pinned) => found.extend(pinned.or(listed).map(|project| (hidden, project))),
                Err(error) => {
                    tracing::warn!(%error, of = hidden.whose(), "the hidden project that this device keeps was not read");
                }
            }
        }
        let pinned_speech = found
            .iter()
            .find_map(|(kind, id)| (*kind == Hidden::Speech).then_some(*id));
        if let Some(speech_id) = pinned_speech
            && let Some(projects) = catalog
                .as_object_mut()
                .and_then(|fields| fields.get_mut("projects"))
                .and_then(Value::as_array_mut)
        {
            projects.retain(|entry| {
                entry
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|id| Uuid::parse_str(id).ok())
                    != Some(speech_id)
            });
        }
        let mut cache = self.inner.projects.lock().await;
        if cache.generation == credentials.generation {
            cache.hidden.extend(found);
        }
    }

    pub(super) async fn refresh_hidden(
        &self,
        credentials: &Credentials,
        project: Uuid,
        hidden: Hidden,
        wanted: Option<u64>,
        force: bool,
        lookups: &mut Lookups,
    ) -> Result<Option<Value>> {
        match self
            .refresh_project_keys(credentials, project, force, lookups)
            .await
        {
            Ok(()) => Ok(Some(json!({"type":hidden.notice(),"sequence":wanted}))),
            Err(Error::Backend {
                status: 403 | 404, ..
            }) => {
                self.forget_hidden_project(project).await;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}
