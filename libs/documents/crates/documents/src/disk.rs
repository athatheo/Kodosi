use std::{
    fs::{self, File, Metadata, Permissions},
    io::{self, Read, Write},
    path::Path,
    time::SystemTime,
};

use sha2::{Digest as _, Sha256};
use tempfile::NamedTempFile;

use crate::MOST_FILE_BYTES;

pub(crate) fn hash_of(bytes: &[u8]) -> document::Hash {
    Sha256::digest(bytes).into()
}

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

    pub(crate) fn current(self, path: &Path) -> bool {
        // Only the Unix stamp includes device, inode and change time. A
        // replacement can preserve size and mtime on every platform.
        cfg!(unix) && fs::symlink_metadata(path).is_ok_and(|meta| self.check(&meta).is_ok())
    }

    fn check(self, metadata: &Metadata) -> io::Result<()> {
        if metadata.is_file() && self == Self::of(metadata) {
            Ok(())
        } else {
            Err(io::Error::other("the file changed during a read or save"))
        }
    }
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

pub(crate) fn replace(
    path: &Path,
    bytes: Vec<u8>,
    expected: Stamp,
) -> io::Result<(Vec<u8>, Stamp)> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("missing document folder"))?;
    let current = fs::symlink_metadata(path)?;
    expected.check(&current)?;
    let mut staged = NamedTempFile::new_in(folder)?;
    staged.write_all(&bytes)?;
    staged.as_file().set_permissions(current.permissions())?;
    staged.as_file().sync_data()?;
    expected.check(&fs::symlink_metadata(path)?)?;
    let saved = staged.persist(path)?;
    Ok((bytes, Stamp::of(&saved.metadata()?)))
}

/// Puts another version of a file beside it, for the same people, under a name that nothing there has.
pub(crate) fn put_beside(path: &Path, bytes: &[u8]) -> io::Result<String> {
    let permissions = fs::metadata(path)?.permissions();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let mut number = 2;
    loop {
        let name = format!("{stem} {number}.{extension}");
        match publish_new(&path.with_file_name(&name), bytes, Some(&permissions)) {
            Ok(()) => return Ok(name),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(error),
        }
    }
}

/// Create a file with the specified permissions without replacing an existing file.
pub fn publish_new(file: &Path, bytes: &[u8], like: Option<&Permissions>) -> io::Result<()> {
    let fill = |mut made: &File| {
        if let Some(like) = like {
            made.set_permissions(like.clone())?;
        }
        made.write_all(bytes)?;
        made.sync_data()
    };
    let mut staging = tempfile::Builder::new();
    staging.prefix(".kodosi-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staging.permissions(Permissions::from_mode(0o666));
    }
    let staged = staging.tempfile_in(
        file.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")),
    )?;
    fill(staged.as_file())?;
    let Err(refused) = staged.persist_noclobber(file) else {
        return Ok(());
    };
    if refused.error.kind() == io::ErrorKind::AlreadyExists {
        return Err(refused.error);
    }
    fill(&File::create_new(file)?).inspect_err(|_| drop(fs::remove_file(file)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_between_read_and_replace_prevents_the_save() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("shared");
        fs::write(&path, b"original")?;
        let (_, before) = read_file(&path)?;
        fs::write(&path, b"changed by another editor")?;
        assert!(replace(&path, b"local".to_vec(), before).is_err());
        assert_eq!(fs::read(&path)?, b"changed by another editor");
        assert_eq!(fs::read_dir(folder.path())?.count(), 1);
        Ok(())
    }
}
