use std::{
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::Path,
    time::SystemTime,
};

use tempfile::NamedTempFile;

use crate::MOST_FILE_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(not(unix))]
    created: Option<SystemTime>,
}

impl Stamp {
    pub(crate) fn of(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            identity: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
            #[cfg(not(unix))]
            created: metadata.created().ok(),
        }
    }

    fn check(self, metadata: &Metadata) -> io::Result<()> {
        if metadata.is_file() && self == Self::of(metadata) {
            Ok(())
        } else {
            Err(io::Error::other("the file changed during a read or save"))
        }
    }
}

// Read the stamp and bytes from the same open file. An editor may replace
// the path while we are reading, or grow it beyond the opening size limit.
pub(crate) async fn read(path: &Path) -> io::Result<(Vec<u8>, Stamp)> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || read_file(&path)).await?
}

pub(crate) fn read_file(path: &Path) -> io::Result<(Vec<u8>, Stamp)> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.len() > MOST_FILE_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    if !metadata.is_file() {
        return Err(io::Error::other("expected a regular document file"));
    }
    let stamp = Stamp::of(&metadata);
    let file = File::open(path)?;
    stamp.check(&file.metadata()?)?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    (&file).take(MOST_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    stamp.check(&file.metadata()?)?;
    if bytes.len() as u64 != stamp.size {
        return Err(io::Error::other("the document changed size during a read"));
    }
    Ok((bytes, stamp))
}

pub(crate) async fn replace(
    path: &Path,
    bytes: Vec<u8>,
    expected: Stamp,
) -> io::Result<(Vec<u8>, Stamp)> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let folder = path
            .parent()
            .ok_or_else(|| io::Error::other("missing document folder"))?;
        let current = fs::symlink_metadata(&path)?;
        expected.check(&current)?;
        let mut staged = NamedTempFile::new_in(folder)?;
        staged.write_all(&bytes)?;
        staged.as_file().set_permissions(current.permissions())?;
        staged.as_file().sync_data()?;
        expected.check(&fs::symlink_metadata(&path)?)?;
        let saved = staged.persist(&path)?;
        Ok((bytes, Stamp::of(&saved.metadata()?)))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_edit_between_read_and_replace_prevents_the_save() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("shared");
        fs::write(&path, b"original")?;
        let (_, before) = read(&path).await?;
        fs::write(&path, b"changed by another editor")?;
        assert!(replace(&path, b"local".to_vec(), before).await.is_err());
        assert_eq!(fs::read(&path)?, b"changed by another editor");
        assert_eq!(fs::read_dir(folder.path())?.count(), 1);
        Ok(())
    }
}
