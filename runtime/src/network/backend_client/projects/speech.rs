use super::{
    BackendClient, CachedProject, Credentials, Error, Hidden, Lookups, Payload, ProjectCache,
    Result, Uuid, invalid,
};
use crate::{identity::recovery::is_recovery_device, speech::Settings};

#[derive(Default, serde::Deserialize, serde::Serialize)]
struct SpeechPin {
    version: u64,
    paused: bool,
}

impl ProjectCache {
    pub(super) fn check_speech(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<&CachedProject> {
        self.alone(credentials, project, Hidden::Speech)?;
        let cached = self.projects.get(&project).ok_or(Error::Stale)?;
        if self.hides(project) != Some(Hidden::Speech)
            || cached.states.values().any(|entry| {
                !entry.state.no_recovery
                    || entry.state.members.keys().ne([&credentials.user_id])
                    || is_recovery_device(&entry.state.device_id)
                    || entry
                        .state
                        .recipients
                        .iter()
                        .any(|r| is_recovery_device(&r.device_id))
            })
        {
            return Err(invalid("Speech settings require a private device key."));
        }
        Ok(cached)
    }
}

impl BackendClient {
    // A failed opt-out must not let a refresh or restart re-enable the same signed item.
    fn pin_speech_version(&self, project: Uuid, version: u64, paused: bool) -> Result<bool> {
        let path = self
            .inner
            .config
            .data_root
            .join("network")
            .join(format!("{project}.speech-version"));
        let prior: SpeechPin = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SpeechPin::default(),
            Err(e) => return Err(e.into()),
        };
        if version < prior.version {
            return Err(Error::Stale);
        }
        if version == prior.version && (!paused || prior.paused) {
            return Ok(prior.paused);
        }
        let pin = SpeechPin { version, paused };
        kodosi_os::fs::write_private(&path, &serde_json::to_vec(&pin)?)?;
        Ok(paused)
    }

    pub(crate) async fn speech_read(&self, account: &str) -> Result<(u64, Settings)> {
        let credentials = self.enrolled_credentials()?;
        if credentials.user_id != account {
            return Err(Error::Stale);
        }
        let Some(project) = self
            .inner
            .projects
            .lock()
            .await
            .hidden
            .get(&Hidden::Speech)
            .copied()
        else {
            return Err(Error::Stale);
        };
        let page = self
            .read_page(&credentials, project, "kind=task&limit=1&after=0")
            .await?;
        let cache = self.inner.projects.lock().await;
        let cached = cache.check_speech(&credentials, project)?;
        let (version, mut settings) = match page.items.as_slice() {
            [] if !page.has_more && page.sequence == 0 => (0, Settings::default()),
            [item]
                if !page.has_more
                    && item.id == project
                    && item.user_id == account
                    && !is_recovery_device(&item.device_id)
                    && item.kind == "task" =>
            {
                if item.version.checked_add(1).is_none() {
                    return Err(invalid("Invalid speech settings."));
                }
                if !cached.states.contains_key(&item.key_version) {
                    return Err(Error::Stale);
                }
                let (entry, content, len) = Self::verify_project_content(
                    cached,
                    project,
                    item,
                    crate::protocol::PROJECT_ITEM_BYTES,
                )?;
                let latest = cached.states.last_key_value().ok_or(Error::Stale)?.1;
                let recovered = cached.keys.contains_key(&latest.state.epoch)
                    && cached.states.values().any(|state| {
                        state.state.epoch > entry.state.epoch && state.state.previous_key.is_none()
                    });
                let settings = if !cached.keys.contains_key(&entry.state.epoch) && recovered {
                    // After losing every enrolled device the owner has to enter a new key.
                    Settings::default()
                } else {
                    let key = cached.keys.get(&content.epoch).ok_or_else(|| {
                        Error::Text(crate::text!("Project history keys are still arriving."))
                    })?;
                    let Payload::Speech { settings } =
                        serde_json::from_slice(&content.decrypt(key, len)?)?
                    else {
                        return Err(invalid("Invalid speech settings."));
                    };
                    settings
                        .validate()
                        .map_err(|_| invalid("Invalid speech settings."))?;
                    settings
                };
                (item.version, settings)
            }
            _ => return Err(invalid("Invalid speech settings.")),
        };
        if self.pin_speech_version(project, version, false)? {
            settings.enabled = false;
        }
        drop(cache);
        self.pin_hidden(&credentials, Hidden::Speech, Some(project))?;
        Ok((version, settings))
    }

    pub(crate) async fn speech_save(
        &self,
        account: &str,
        revision: u64,
        settings: &Settings,
    ) -> Result<()> {
        let credentials = self.enrolled_credentials()?;
        if credentials.user_id != account {
            return Err(Error::Stale);
        }
        if !settings.enabled && revision > 0 {
            let cache = self.inner.projects.lock().await;
            cache.current(&credentials)?;
            let project = self
                .pinned_hidden(&credentials, Hidden::Speech)?
                .ok_or(Error::Stale)?;
            self.pin_speech_version(project, revision, true)?;
        }
        let project = self.own_hidden(&credentials, Hidden::Speech).await?;
        self.refresh_project_keys(&credentials, project, true, &mut Lookups::default())
            .await?;
        self.check_credentials(&credentials)?;
        let payload = Payload::Speech {
            settings: settings.clone(),
        };
        self.project_write(&credentials, project, project, "task", revision, &payload)
            .await?;
        let cache = self.inner.projects.lock().await;
        cache.check_speech(&credentials, project)?;
        let next = revision
            .checked_add(1)
            .ok_or_else(|| invalid("Invalid speech settings."))?;
        self.pin_speech_version(project, next, false)?;
        Ok(())
    }
}
