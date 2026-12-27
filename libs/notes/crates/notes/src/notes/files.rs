use std::io;

use super::Notes;
use crate::{
    body::{Body, FileMeta},
    book::{File, Unit},
    contract::{MOST_FILE_BYTES, MOST_NAME_CHARS, ToView},
};

const MOST_FILE_UNIT_BYTES: usize = 34 * 1024;

impl Notes {
    /// Attachments missing their data. A local-only attachment has a path in place of stored
    /// bytes.
    pub(super) fn without_bytes(&self, page: &Body, before: &Body) -> Vec<String> {
        page.files
            .iter()
            .filter(|(id, _)| !before.files.contains_key(*id))
            .filter(|(id, meta)| match self.units.get(&format!("file:{id}")) {
                Some(replica) => replica.local.is_blank(),
                None => meta.local_path.is_none(),
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Lets go of attachments that no page shows.
    pub(super) fn drop_files(&mut self, ids: impl IntoIterator<Item = String>) -> io::Result<()> {
        for id in ids {
            let shown = |unit: &Unit| unit.bodies().any(|body| body.files.contains_key(&id));
            if !self.units.values().any(|replica| shown(&replica.local)) {
                self.clear(&format!("file:{id}"))?;
            }
        }
        Ok(())
    }

    /// Keeps what is in an attachment, if it is whole.
    pub(super) fn put_file(&mut self, id: &str, meta: &FileMeta, data: String) -> io::Result<()> {
        let file = File {
            name: meta.name.chars().take(MOST_NAME_CHARS).collect(),
            mime: meta.mime.chars().take(128).collect(),
            size: meta.size,
            data,
        };
        let name = format!("file:{id}");
        let Some(next) = self.replica(&name).filter(|_| is_whole(&file)) else {
            return Ok(());
        };
        let local = Unit::File(file);
        if next.local != local && local.encode().len() <= MOST_FILE_UNIT_BYTES {
            self.write(&name, next, local)?;
        }
        Ok(())
    }

    pub(super) fn file(&self, to: String, id: String) -> ToView {
        let file = match self.units.get(&format!("file:{id}")).map(|r| &r.local) {
            Some(Unit::File(file)) => file.clone(),
            _ => File::default(),
        };
        ToView::File { to, id, file }
    }
}

pub(super) fn is_whole(file: &File) -> bool {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    (1..=MOST_FILE_BYTES as u64).contains(&file.size)
        && file.data.len() == (file.size as usize).div_ceil(3) * 4
        && STANDARD
            .decode(&file.data)
            .is_ok_and(|bytes| bytes.len() as u64 == file.size)
}
