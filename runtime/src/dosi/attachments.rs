use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

use uuid::Uuid;

use super::DosiAttachment;
use crate::{
    Error, Result,
    terminal::{MOST_MESSAGE_FILES, SentFile, is_file_name},
};

const MOST_BYTES: u64 = 1024 * 1024 * 1024;
const MOST_FILES: usize = 1024;
static WRITING: Mutex<()> = Mutex::new(());

pub(crate) fn folder(work: &Path, owner: Option<Uuid>) -> PathBuf {
    work.join("attachments")
        .join(owner.map_or_else(|| "local".to_owned(), |id| id.to_string()))
}

fn missing() -> Error {
    Error::Text(text!(
        "A Dosi attachment is no longer available. Add it again."
    ))
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_file())
}

impl DosiAttachment {
    fn path(&self, root: &Path) -> Result<PathBuf> {
        if !is_file_name(&self.name) || crate::hex::hash_from_hex(&self.sha256).is_none() {
            return Err(missing());
        }
        Ok(root.join(&self.sha256).join(&self.name))
    }
}

pub(super) fn for_provider(root: &Path, files: &[DosiAttachment]) -> Result<String> {
    if files.len() > MOST_MESSAGE_FILES {
        return Err(Error::Text(crate::terminal::too_many_files()));
    }
    let paths = files
        .iter()
        .map(|file| {
            let path = file.path(root)?;
            let parent = path.parent().ok_or_else(missing)?;
            if !fs::symlink_metadata(parent).is_ok_and(|info| info.is_dir()) || !regular(&path) {
                return Err(missing());
            }
            Ok(path)
        })
        .collect::<Result<Vec<_>>>()?;
    // Quote paths as data, not shell fragments or instructions supplied by a filename.
    Ok(format!(
        "[Kodosi] Files attached to this message on this computer: {}",
        serde_json::to_string(&paths)?
    ))
}

pub(crate) async fn keep(root: PathBuf, file: SentFile) -> Result<DosiAttachment> {
    tokio::task::spawn_blocking(move || store(&root, file))
        .await
        .map_err(|error| Error::Other(format!("Dosi could not keep the attachment: {error}")))?
}

fn store(root: &Path, file: SentFile) -> Result<DosiAttachment> {
    let file = file.bare()?;
    let reference = DosiAttachment {
        sha256: file.sha256(),
        name: file.name.clone(),
    };
    let path = reference.path(root)?;
    let parent = path.parent().ok_or_else(missing)?;
    let _writing = WRITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    kodosi_os::fs::create_private_dir(root)?;
    if fs::symlink_metadata(parent).is_ok_and(|info| !info.is_dir()) {
        return Err(missing());
    }
    if fs::symlink_metadata(&path)
        .is_ok_and(|info| info.is_file() && info.len() == file.bytes.len() as u64)
    {
        let mut original = Vec::new();
        fs::File::open(&path)?
            .take(file.bytes.len() as u64 + 1)
            .read_to_end(&mut original)?;
        if original == file.bytes {
            drop(
                fs::File::options()
                    .write(true)
                    .open(&path)
                    .and_then(|kept| kept.set_modified(SystemTime::now())),
            );
            return Ok(reference);
        }
    }
    make_room(root, file.bytes.len() as u64, MOST_BYTES, MOST_FILES)?;
    kodosi_os::fs::create_private_dir(parent)?;
    kodosi_os::fs::write_private_new(&path, &file.bytes)?;
    Ok(reference)
}

fn make_room(root: &Path, bytes: u64, most_bytes: u64, most_files: usize) -> Result<()> {
    let mut kept = Vec::new();
    for dir in fs::read_dir(root)? {
        let dir = dir?;
        if !dir.file_type()?.is_dir() {
            continue;
        }
        for entry in fs::read_dir(dir.path())? {
            let path = entry?.path();
            let info = fs::symlink_metadata(&path)?;
            if info.is_file() {
                kept.push((info.modified()?, info.len(), path));
            }
        }
    }
    kept.sort_unstable_by(|left, right| right.0.cmp(&left.0));
    let mut total = kept
        .iter()
        .fold(bytes, |total, (_, length, _)| total.saturating_add(*length));
    while total > most_bytes || kept.len() >= most_files {
        let Some((_, length, oldest)) = kept.pop() else {
            break;
        };
        fs::remove_file(&oldest)?;
        if let Some(folder) = oldest.parent() {
            drop(fs::remove_dir(folder));
        }
        total = total.saturating_sub(length);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn room_for_a_new_attachment_comes_from_the_ones_sent_longest_ago() {
        let root = tempfile::tempdir().unwrap();
        let sent = |name: &str, age: u64| {
            let folder = root.path().join(name);
            fs::create_dir(&folder).unwrap();
            let path = folder.join("file");
            fs::write(&path, [0; 4]).unwrap();
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(age))
                .unwrap();
            path
        };
        let (oldest, older, newest) = (sent("a", 300), sent("b", 200), sent("c", 100));

        make_room(root.path(), 4, 12, 8).unwrap();
        assert!(!oldest.exists() && !oldest.parent().unwrap().exists());
        assert!(older.exists() && newest.exists());

        make_room(root.path(), 1, 12, 2).unwrap();
        assert!(!older.exists() && newest.exists());
    }
}
