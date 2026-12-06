use std::collections::BTreeSet;

use super::{
    BackendClient, Credentials, Error, Hidden, Item, PAGE_LIMIT, Payload, ProjectCache, Result,
    Uuid,
};
use crate::dosi::{DosiEntry, DosiLog, DosiRecord, SharedInstructions, SharedUser};
#[cfg(feature = "host")]
use crate::dosi::{DosiMemoryLine, MemoryChange};

pub(super) const RECORDS: &str = "network/dosi-records.json";

/// The memory is one item beside the instructions, whose item has the project's own id.
const fn memory_item(project: Uuid) -> Uuid {
    Uuid::from_u128(project.as_u128() ^ 1)
}

/// The user profile (`USER.md`) sits beside the instructions and memory in the same hidden project.
const fn user_item(project: Uuid) -> Uuid {
    Uuid::from_u128(project.as_u128() ^ 2)
}

/// What the item of the instructions, user profile, or memory holds, and the device that wrote it.
#[derive(Default)]
struct Kept {
    instructions: Option<String>,
    user: Option<String>,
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
                    kept.instructions = Some(item.device_id.clone());
                }
                Ok(Payload::DosiUser { text })
                    if item.kind == "task" && item.id == user_item(project) =>
                {
                    log.user = Some(SharedUser { text });
                    kept.user = Some(item.device_id.clone());
                }
                Ok(Payload::DosiMemory { lines })
                    if item.kind == "task" && item.id == memory_item(project) =>
                {
                    log.memory = Some(lines);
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
        let payload = Payload::DosiInstructions {
            text: instructions.text,
        };
        self.dosi_save_item(|project| project, &payload).await
    }

    #[cfg(feature = "host")]
    pub(crate) async fn dosi_save_user(&self, user: SharedUser) -> Result<()> {
        let payload = Payload::DosiUser { text: user.text };
        self.dosi_save_item(user_item, &payload).await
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

    /// Puts `changes` on top of the lines that the person's devices keep on the server. `lines` is
    /// this computer's memory with the changes, and takes their place when no device of the person
    /// wrote them.
    #[cfg(feature = "host")]
    pub(crate) async fn dosi_keep(
        &self,
        lines: Vec<DosiMemoryLine>,
        changes: &[MemoryChange],
    ) -> Result<Vec<DosiMemoryLine>> {
        let credentials = self.enrolled_credentials()?;
        let project = self.own_hidden(&credentials, Hidden::Dosi).await?;
        let item = memory_item(project);
        let kept = async {
            for _ in 0..3 {
                let page = self
                    .read_page(
                        &credentials,
                        project,
                        &format!("kind=task&limit={PAGE_LIMIT}&after=0"),
                    )
                    .await?;
                let (mut log, mut writers) = (DosiLog::default(), Kept::default());
                let devices = {
                    let cache = self.inner.projects.lock().await;
                    cache.dosi_records(
                        &credentials,
                        project,
                        &page.items,
                        &mut log,
                        &mut writers,
                    )?;
                    cache.dosi_devices(&credentials, project)
                };
                let known = log.memory.filter(|_| {
                    writers
                        .memory
                        .is_some_and(|device| devices.contains(&device))
                });
                if changes.is_empty()
                    && let Some(known) = known
                {
                    return Ok(known);
                }
                let lines = known.map_or_else(
                    || lines.clone(),
                    |mut known| {
                        for change in changes {
                            crate::dosi::apply_memory(&mut known, change);
                        }
                        known
                    },
                );
                let version = page
                    .items
                    .iter()
                    .find(|known| known.id == item)
                    .map_or(0, |known| known.version);
                let payload = Payload::DosiMemory {
                    lines: lines.clone(),
                };
                match self
                    .project_write(&credentials, project, item, "task", version, &payload)
                    .await
                {
                    Err(Error::Backend { status: 409, .. }) => {}
                    written => return written.map(|_| lines),
                }
            }
            Err(Error::Busy)
        }
        .await;
        self.hidden_kept(&credentials, Hidden::Dosi, project, kept)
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
                    .user
                    .is_some_and(|device| !log.devices.contains(&device))
                {
                    log.user = None;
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
