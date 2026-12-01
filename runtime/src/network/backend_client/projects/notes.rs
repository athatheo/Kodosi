use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};

use super::{
    BackendClient, Credentials, Error, Hidden, Item, PAGE_LIMIT, Payload, ProjectCache, Result,
    Uuid,
};
use crate::network::crypto;

const UNIT_DOMAIN: &[u8] = b"kodosi-note-unit-v1";
/// The limit that the server names when the project has no room for the write.
const FULL: &str = "project-data";

/// A unit of the person's notebook as stored in their notes project.
pub(crate) struct NoteUnit {
    pub(crate) unit: String,
    pub(crate) version: u64,
    pub(crate) bytes: Vec<u8>,
}

/// One page of what the notes project holds beyond what a device has already read.
pub(crate) struct NotesPage {
    pub(crate) project: Uuid,
    /// The next read continues after this sequence.
    pub(crate) sequence: u64,
    pub(crate) units: Vec<NoteUnit>,
    pub(crate) more: bool,
    /// The project holds less than the device has read, so this read returned nothing and the
    /// next one starts from the beginning.
    pub(crate) lost: bool,
}

pub(crate) enum NoteWrite {
    /// The project accepted the unit at this sequence.
    Taken(u64),
    /// Conflict: the project holds a different version of the unit than the one the write
    /// replaces.
    Changed,
    /// The project has no room for the unit.
    Full,
    /// The project will never accept the unit as it is.
    Refused,
    /// The person's notes are in a different project now.
    Moved,
}

/// Each unit maps to exactly one item in a project. Two devices that create the same unit while
/// apart therefore write the same item, and one of them learns of the other's.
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
            match BackendClient::project_payload(cached, project, item) {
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
    /// Reads the next page of the person's notes project. `heard` is how far this device has
    /// read: the project and the sequence it reached. A device that last read a different project
    /// reads from the start.
    pub(crate) async fn notes_read(&self, heard: Option<(Uuid, u64)>) -> Result<NotesPage> {
        let credentials = self.enrolled_credentials()?;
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

    /// Writes a unit to the notes project `project`, replacing version `expected` of that unit.
    pub(crate) async fn notes_write(
        &self,
        project: Uuid,
        unit: &str,
        expected: u64,
        bytes: &[u8],
    ) -> Result<NoteWrite> {
        let credentials = self.enrolled_credentials()?;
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
