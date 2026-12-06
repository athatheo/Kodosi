use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};

use super::{
    BackendClient, Credentials, Error, Hidden, Item, PAGE_LIMIT, Payload, ProjectCache, Result,
    Uuid,
};
use crate::{network::crypto, protocol::NOTE_ITEM_BYTES};

const UNIT_DOMAIN: &[u8] = b"kodosi-note-unit-v1";
const FULL: &str = "project-data";

pub(crate) struct NoteUnit {
    pub(crate) unit: String,
    pub(crate) version: u64,
    pub(crate) bytes: Vec<u8>,
}

pub(crate) struct NotesPage {
    pub(crate) project: Uuid,
    pub(crate) sequence: u64,
    pub(crate) units: Vec<NoteUnit>,
    pub(crate) more: bool,
    pub(crate) lost: bool,
}

pub(crate) enum NoteWrite {
    Taken(u64),
    Changed,
    Full,
    TooLarge,
    Refused,
    Moved,
}

fn note_item(project: Uuid, unit: &str) -> Result<Uuid> {
    let named = crypto::signed_fields(UNIT_DOMAIN, &[project.as_bytes(), unit.as_bytes()])?;
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &named);
    let mut id = [0; 16];
    id.copy_from_slice(&hash.as_ref()[..16]);
    Ok(uuid::Builder::from_custom_bytes(id).into_uuid())
}

impl ProjectCache {
    fn note_units(
        &self,
        credentials: &Credentials,
        project: Uuid,
        items: &[Item],
    ) -> Result<Vec<NoteUnit>> {
        self.alone(credentials, project, Hidden::Notes)?;
        let cached = self
            .projects
            .get(&project)
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        let mut units = Vec::new();
        for item in items {
            if item.user_id != credentials.user_id || item.kind != "task" {
                continue;
            }
            match BackendClient::read_project_payload(cached, project, item, NOTE_ITEM_BYTES) {
                Ok(Payload::Note { unit, data }) => {
                    match (note_item(project, &unit), BASE64.decode(data)) {
                        (Ok(id), Ok(bytes)) if id == item.id => units.push(NoteUnit {
                            unit,
                            version: item.version,
                            bytes,
                        }),
                        _ => {
                            tracing::debug!(item = %item.id, "a note in the item of another unit was passed over");
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::debug!(%error, "a note that this device cannot read was passed over");
                }
            }
        }
        Ok(units)
    }
}

impl BackendClient {
    fn notes_credentials(&self, account: Uuid) -> Result<Credentials> {
        let credentials = self.enrolled_credentials()?;
        if Uuid::parse_str(&credentials.user_id).ok() != Some(account) {
            return Err(Error::Stale);
        }
        Ok(credentials)
    }

    pub(crate) async fn notes_read(
        &self,
        account: Uuid,
        heard: Option<(Uuid, u64)>,
    ) -> Result<NotesPage> {
        let credentials = self.notes_credentials(account)?;
        let project = self.own_hidden(&credentials, Hidden::Notes).await?;
        let after = heard
            .filter(|(known, _)| *known == project)
            .map_or(0, |(_, sequence)| sequence);
        let read = self.read_notes(&credentials, project, after).await;
        self.hidden_kept(&credentials, Hidden::Notes, project, read)
            .await
    }

    async fn read_notes(
        &self,
        credentials: &Credentials,
        project: Uuid,
        after: u64,
    ) -> Result<NotesPage> {
        self.inner
            .projects
            .lock()
            .await
            .writing_key(credentials, project)?;
        let page = self
            .read_page(
                credentials,
                project,
                &format!("limit={PAGE_LIMIT}&after={after}"),
            )
            .await?;
        if page.sequence < after {
            return Ok(NotesPage {
                project,
                sequence: 0,
                units: Vec::new(),
                more: true,
                lost: true,
            });
        }
        let units =
            self.inner
                .projects
                .lock()
                .await
                .note_units(credentials, project, &page.items)?;
        Ok(NotesPage {
            project,
            sequence: page.read_through(after)?,
            units,
            more: page.has_more,
            lost: false,
        })
    }

    pub(crate) async fn notes_write(
        &self,
        account: Uuid,
        project: Uuid,
        unit: &str,
        expected: u64,
        bytes: &[u8],
    ) -> Result<NoteWrite> {
        let credentials = self.notes_credentials(account)?;
        if bytes.len() > NOTE_ITEM_BYTES {
            return Ok(NoteWrite::TooLarge);
        }
        if self.own_hidden(&credentials, Hidden::Notes).await? != project {
            return Ok(NoteWrite::Moved);
        }
        let payload = Payload::Note {
            unit: unit.to_owned(),
            data: BASE64.encode(bytes),
        };
        let item = note_item(project, unit)?;
        match self
            .project_write(&credentials, project, item, "task", expected, &payload)
            .await
        {
            Ok(sequence) => Ok(NoteWrite::Taken(sequence)),
            Err(Error::Backend { status: 409, .. }) => Ok(NoteWrite::Changed),
            Err(Error::Backend {
                limit: Some(limit), ..
            }) if limit == FULL => Ok(NoteWrite::Full),
            Err(Error::Backend {
                limit: Some(limit), ..
            }) if limit == "note-unit" => Ok(NoteWrite::TooLarge),
            Err(error) if error.never_taken() => Ok(NoteWrite::Refused),
            Err(error) => {
                self.hidden_kept(&credentials, Hidden::Notes, project, Err(error))
                    .await
            }
        }
    }
}

#[cfg(test)]
#[path = "notes_tests.rs"]
pub(crate) mod tests;
