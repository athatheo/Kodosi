use std::collections::BTreeSet;

use super::{
    BackendClient, Credentials, Error, Hidden, Item, PAGE_LIMIT, Payload, ProjectCache, Result,
    Uuid,
};
use crate::dosi::{DosiEntry, DosiLog, DosiRecord, SharedInstructions, SharedMemory};

pub(super) const RECORDS: &str = "network/dosi-records.json";

/// `MEMORY.md` sits beside `SOUL.md` (whose item has the project's own id) in the same hidden project.
const fn memory_item(project: Uuid) -> Uuid {
    Uuid::from_u128(project.as_u128() ^ 1)
}

/// Which device wrote the synced instructions or memory item.
#[derive(Default)]
struct Kept {
    instructions: Option<String>,
    memory: Option<String>,
}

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
        kept: &mut Kept,
    ) -> Result<()> {
        self.alone(credentials, project, Hidden::Dosi)?;
        let cached = self
            .projects
            .get(&project)
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        for item in items {
            if item.user_id != credentials.user_id {
                continue;
            }
            let limit = if item.kind == "message" {
                crate::protocol::DOSI_MESSAGE_BYTES
            } else {
                crate::protocol::PROJECT_ITEM_BYTES
            };
            match BackendClient::read_project_payload(cached, project, item, limit) {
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
                    kept.instructions = Some(item.device_id.clone());
                }
                Ok(Payload::DosiMemory { text })
                    if item.kind == "task" && item.id == memory_item(project) =>
                {
                    log.memory = Some(SharedMemory { text });
                    kept.memory = Some(item.device_id.clone());
                }
                Ok(_) => {}
                Err(error) => tracing::debug!(%error, "Dosi passed over a record it cannot read"),
            }
        }
        Ok(())
    }
}

impl BackendClient {
    pub(crate) async fn dosi_write(&self, record: DosiRecord) -> Result<u64> {
        let credentials = self.enrolled_credentials()?;
        let project = self.own_hidden(&credentials, Hidden::Dosi).await?;
        let id = Uuid::now_v7();
        let mut payload = Payload::Dosi { record };
        let mut written = self
            .project_write(&credentials, project, id, "message", 0, &payload)
            .await;
        if let Err(Error::Backend {
            status: 403,
            limit: Some(limit),
            ..
        }) = &written
            && matches!(limit.as_str(), "dosi-message" | "project-data")
            && let Payload::Dosi { record } = &mut payload
            && record.shorten_reply()
        {
            written = self
                .project_write(&credentials, project, id, "message", 0, &payload)
                .await;
        }
        self.hidden_kept(&credentials, Hidden::Dosi, project, written)
            .await
    }

    #[cfg(feature = "host")]
    pub(crate) async fn dosi_save(&self, instructions: SharedInstructions) -> Result<()> {
        let payload = Payload::DosiInstructions {
            text: instructions.text,
        };
        self.dosi_save_item(|project| project, &payload).await
    }

    #[cfg(feature = "host")]
    pub(crate) async fn dosi_save_memory(&self, memory: SharedMemory) -> Result<()> {
        let payload = Payload::DosiMemory { text: memory.text };
        self.dosi_save_item(memory_item, &payload).await
    }

    #[cfg(feature = "host")]
    async fn dosi_save_item(&self, item_of: fn(Uuid) -> Uuid, payload: &Payload) -> Result<()> {
        let credentials = self.enrolled_credentials()?;
        let project = self.own_hidden(&credentials, Hidden::Dosi).await?;
        let item = item_of(project);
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
                    .find(|known| known.id == item)
                    .map_or(0, |known| known.version);
                match self
                    .project_write(&credentials, project, item, "task", version, payload)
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
        let mut kept = Kept::default();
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
            cache.dosi_records(credentials, project, &page.items, &mut log, &mut kept)?;
            if !page.has_more {
                log.devices = cache.dosi_devices(credentials, project);
                if kept
                    .instructions
                    .is_some_and(|device| !log.devices.contains(&device))
                {
                    log.instructions = None;
                }
                if kept
                    .memory
                    .is_some_and(|device| !log.devices.contains(&device))
                {
                    log.memory = None;
                }
                log.sequence = page.read_through(after)?;
                return Ok(log);
            }
            drop(cache);
            after = page.read_through(after)?;
        }
    }
}
