use std::collections::BTreeSet;

use super::{
    BackendClient, Credentials, Error, Hidden, Item, PAGE_LIMIT, Payload, ProjectCache, Result,
    Uuid,
};
use crate::dosi::{DosiEntry, DosiLog, DosiRecord, SharedInstructions};

/// The project of the records that Dosi keeps on this device, for each person.
pub(super) const RECORDS: &str = "network/dosi-records.json";

impl ProjectCache {
    fn dosi_devices(&self, credentials: &Credentials, project: Uuid) -> BTreeSet<String> {
        self.projects
            .get(&project)
            .and_then(|cached| cached.states.last_key_value())
            .and_then(|(_, state)| state.identities.get(&credentials.user_id))
            .map_or_default(|identity| {
                identity
                    .devices
                    .keys()
                    .filter(|device| !crate::identity::recovery::is_recovery_device(device))
                    .cloned()
                    .collect()
            })
    }

    fn dosi_records(
        &self,
        credentials: &Credentials,
        project: Uuid,
        items: &[Item],
        log: &mut DosiLog,
    ) -> Result<Option<String>> {
        self.alone(credentials, project, Hidden::Dosi)?;
        let cached = self
            .projects
            .get(&project)
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        let mut instructed = None;
        for item in items {
            if item.user_id != credentials.user_id {
                continue;
            }
            match BackendClient::project_payload(cached, project, item) {
                Ok(Payload::Dosi { record }) if item.kind == "message" => {
                    log.entries.push(DosiEntry {
                        sequence: item.sequence,
                        mine: item.device_id == credentials.keys.device_id,
                        device: item.device_id.clone(),
                        record,
                    });
                }
                Ok(Payload::DosiInstructions { text })
                    if item.kind == "task" && item.id == project =>
                {
                    log.instructions = Some(SharedInstructions { text });
                    instructed = Some(item.device_id.clone());
                }
                Ok(_) => {}
                Err(error) => tracing::debug!(%error, "Dosi passed over a record it cannot read"),
            }
        }
        Ok(instructed)
    }
}

impl BackendClient {
    pub(crate) async fn dosi_write(&self, record: &DosiRecord) -> Result<u64> {
        let credentials = self.enrolled_credentials()?;
        let project = self.own_hidden(&credentials, Hidden::Dosi).await?;
        let payload = Payload::Dosi {
            record: record.clone(),
        };
        let written = self
            .project_write(
                &credentials,
                project,
                Uuid::now_v7(),
                "message",
                0,
                &payload,
            )
            .await;
        self.hidden_kept(&credentials, Hidden::Dosi, project, written)
            .await
    }

    #[cfg(feature = "host")]
    pub(crate) async fn dosi_save(&self, instructions: SharedInstructions) -> Result<()> {
        let credentials = self.enrolled_credentials()?;
        let project = self.own_hidden(&credentials, Hidden::Dosi).await?;
        let payload = Payload::DosiInstructions {
            text: instructions.text,
        };
        let saved = async {
            for _ in 0..3 {
                let page = self
                    .read_page(
                        &credentials,
                        project,
                        &format!("kind=task&limit={PAGE_LIMIT}&after=0"),
                    )
                    .await?;
                let version = page
                    .items
                    .iter()
                    .find(|item| item.id == project)
                    .map_or(0, |item| item.version);
                match self
                    .project_write(&credentials, project, project, "task", version, &payload)
                    .await
                {
                    Err(Error::Backend { status: 409, .. }) => {}
                    written => return written.map(|_| ()),
                }
            }
            Err(Error::Busy)
        }
        .await;
        self.hidden_kept(&credentials, Hidden::Dosi, project, saved)
            .await
    }

    pub(crate) async fn dosi_read(&self, after: u64) -> Result<DosiLog> {
        let credentials = self.enrolled_credentials()?;
        let project = self.own_hidden(&credentials, Hidden::Dosi).await?;
        // Another project, such as the one that replaces Dosi's after the person starts fresh,
        // numbers other records the same way, so the device reads it from the start.
        if after > 0
            && self
                .project_kept(RECORDS, &credentials)?
                .is_some_and(|records| records != project)
        {
            return Ok(DosiLog {
                reset: true,
                ..DosiLog::default()
            });
        }
        let read = self.read_dosi(&credentials, project, after).await;
        let log = self
            .hidden_kept(&credentials, Hidden::Dosi, project, read)
            .await?;
        self.keep_project(RECORDS, &credentials, Some(project))?;
        Ok(log)
    }

    async fn read_dosi(
        &self,
        credentials: &Credentials,
        project: Uuid,
        after: u64,
    ) -> Result<DosiLog> {
        self.inner
            .projects
            .lock()
            .await
            .writing_key(credentials, project)?;
        let mut log = DosiLog::default();
        let mut instructed = None;
        let mut after = after;
        loop {
            let page = self
                .read_page(
                    credentials,
                    project,
                    &format!("limit={PAGE_LIMIT}&after={after}"),
                )
                .await?;
            if page.sequence < after {
                log.reset = true;
                return Ok(log);
            }
            let cache = self.inner.projects.lock().await;
            if let Some(device) = cache.dosi_records(credentials, project, &page.items, &mut log)? {
                instructed = Some(device);
            }
            if !page.has_more {
                log.devices = cache.dosi_devices(credentials, project);
                if instructed.is_some_and(|device| !log.devices.contains(&device)) {
                    log.instructions = None;
                }
                log.sequence = page.read_through(after)?;
                return Ok(log);
            }
            drop(cache);
            after = page.read_through(after)?;
        }
    }
}
