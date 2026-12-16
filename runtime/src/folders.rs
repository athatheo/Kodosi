use std::{
    io::{BufReader, Read as _},
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    Error, Result,
    protocol::{FolderList, directory_input},
};

const SHOWN: usize = 500;
const READ: usize = 20_000;
const RECENT: usize = 48;
const MAX_RECENT_BYTES: u64 = 512 * 1024;
const WAIT: Duration = Duration::from_secs(5);
const FILE: &str = "folders.json";

pub(crate) struct Recent {
    file: PathBuf,
    folders: Vec<String>,
}

impl Recent {
    pub(crate) fn load(data_root: &Path) -> Self {
        let file = data_root.join(FILE);
        let saved = std::fs::File::open(&file)
            .ok()
            .and_then(|input| {
                let reader = BufReader::new(input.take(MAX_RECENT_BYTES));
                serde_json::from_reader::<_, Vec<String>>(reader).ok()
            })
            .unwrap_or_default();
        let mut folders = Vec::new();
        append_unique(&mut folders, saved);
        Self { file, folders }
    }

    pub(crate) fn remember(&mut self, folder: &str) {
        if self.folders.first().is_some_and(|first| first == folder)
            || directory_input(folder).is_err()
        {
            return;
        }
        self.folders.retain(|known| known != folder);
        self.folders.insert(0, folder.to_owned());
        self.folders.truncate(RECENT);
        let saved = serde_json::to_vec(&self.folders)
            .map_err(Error::from)
            .and_then(|bytes| Ok(kodosi_os::fs::write_private(&self.file, &bytes)?));
        if let Err(error) = saved {
            tracing::warn!(%error, "could not save the recent folders");
        }
    }

    pub(crate) fn with(&self, running: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut recent = self.folders.clone();
        append_unique(&mut recent, running);
        recent
    }
}

fn append_unique(recent: &mut Vec<String>, folders: impl IntoIterator<Item = String>) {
    for folder in folders {
        if recent.len() == RECENT {
            break;
        }
        if !recent.contains(&folder) && directory_input(&folder).is_ok() {
            recent.push(folder);
        }
    }
}

pub(crate) async fn list(
    home: PathBuf,
    path: Option<String>,
    recent: Vec<String>,
) -> Result<FolderList> {
    let folder = path.map_or_else(|| home.clone(), PathBuf::from);
    if !folder.is_absolute() {
        return Err(Error::Refused(text!(
            "Choose a folder by its full path on that computer."
        )));
    }
    let listing = move || {
        let home = kodosi_os::fs::canonicalize(&home).unwrap_or(home);
        read(&folder).map(|(folder, folders)| (home, folder, folders))
    };
    let (home, folder, folders) = tokio::time::timeout(WAIT, tokio::task::spawn_blocking(listing))
        .await
        .map_err(|_| Error::Refused(text!("The folder did not open in time.")))?
        .map_err(std::io::Error::from)??;
    Ok(FolderList {
        parent: folder.parent().map(text).transpose()?,
        path: text(&folder)?,
        home: text(&home)?,
        folders,
        recent,
    })
}

fn read(folder: &Path) -> Result<(PathBuf, Vec<String>)> {
    let folder = kodosi_os::fs::canonicalize(folder).map_err(|error| unreadable(&error))?;
    let mut folders = Vec::new();
    let entries = std::fs::read_dir(&folder).map_err(|error| unreadable(&error))?;
    for entry in entries.take(READ) {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let directory = entry.file_type().is_ok_and(|kind| {
            kind.is_dir()
                || kind.is_symlink() && entry.path().metadata().is_ok_and(|meta| meta.is_dir())
        });
        if directory && !name.starts_with('.') && !hidden(&entry) {
            folders.push(name);
        }
    }
    folders.sort_by_cached_key(|name| name.to_lowercase());
    folders.truncate(SHOWN);
    Ok((folder, folders))
}

#[cfg(target_os = "macos")]
fn hidden(entry: &std::fs::DirEntry) -> bool {
    use std::os::macos::fs::MetadataExt;
    const UF_HIDDEN: u32 = 0x8000;
    entry
        .metadata()
        .is_ok_and(|meta| meta.st_flags() & UF_HIDDEN != 0)
}

#[cfg(windows)]
fn hidden(entry: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    entry
        .metadata()
        .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
}

#[cfg(not(any(target_os = "macos", windows)))]
const fn hidden(_: &std::fs::DirEntry) -> bool {
    false
}

fn unreadable(error: &std::io::Error) -> Error {
    match error.kind() {
        std::io::ErrorKind::NotFound => Error::Text(text!("This folder is not there.")),
        std::io::ErrorKind::PermissionDenied => {
            Error::Text(text!("Kodosi cannot open this folder."))
        }
        _ => Error::Refused(text!(
            "Kodosi cannot open this folder: {error}",
            error = crate::text::Text::plain(error.to_string())
        )),
    }
}

fn text(path: &Path) -> Result<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::Refused(text!("The folder name is not text that Kodosi can show.")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_keeps_long_recent_paths_in_selection_order_even_with_running_sessions() {
        let root = tempfile::tempdir().unwrap();
        let mut history = Recent::load(root.path());
        let nested = "long name/".repeat(300);
        let mut folders: Vec<_> = (0..RECENT).map(|id| format!("/{nested}{id}")).collect();
        for path in &folders {
            history.remember(path);
        }
        history.remember(&folders[0]);
        folders[1..].reverse();

        let reopened = Recent::load(root.path());
        assert_eq!(
            reopened.with([folders[1].clone(), "/other".into()]),
            folders
        );
    }
}
