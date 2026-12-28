//! The folders of this computer, as another device browses them, and the recent ones.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{Error, Result, check::directory, protocol::FolderList, saver::Saver};

const SHOWN: usize = 500;
const READ: usize = 20_000;
const RECENT: usize = 48;
const WAIT: Duration = Duration::from_secs(5);
const FILE: &str = "folders.json";

pub(crate) async fn existing(directory: PathBuf) -> Result<PathBuf> {
    if !directory.is_absolute() {
        return Err(Error::Refused(text!(
            "Choose a folder by its full path on that computer."
        )));
    }
    let shown = directory.display().to_string();
    let missing = || Error::Refused(text!("There is no folder {folder}.", folder = &shown));
    let directory = tokio::task::spawn_blocking(move || kodosi_os::fs::canonicalize(&directory))
        .await
        .map_err(std::io::Error::from)?
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => missing(),
            _ => Error::Io(error),
        })?;
    if tokio::fs::metadata(&directory).await?.is_dir() {
        Ok(directory)
    } else {
        Err(missing())
    }
}

pub(crate) struct ProjectFolders {
    accounts: BTreeMap<String, BTreeMap<String, String>>,
    unlisted: BTreeMap<String, BTreeSet<String>>,
    saver: Saver,
}

impl ProjectFolders {
    pub(crate) fn load(root: &Path) -> Self {
        let (accounts, saver) = Saver::load(root.join("project-folders.json"), "project folders");
        Self {
            accounts,
            unlisted: BTreeMap::new(),
            saver,
        }
    }

    pub(crate) fn get(&self, user: &str, project: &str) -> Option<String> {
        let path = self.accounts.get(user)?.get(project)?;
        directory(path, "folder").ok()?;
        Some(path.clone())
    }

    pub(crate) fn set(
        &mut self,
        user: &str,
        project: &str,
        path: Option<&str>,
        listed: bool,
    ) -> Result<impl Future<Output = Result<()>> + use<>> {
        let mut accounts = self.accounts.clone();
        let folders = accounts.entry(user.to_owned()).or_default();
        if let Some(path) = path {
            folders.insert(project.to_owned(), path.to_owned());
        } else {
            folders.remove(project);
        }
        let bytes = serde_json::to_vec(&accounts)?;
        if bytes.len() > crate::saver::MOST_SETTINGS_BYTES {
            return Err(Error::Busy);
        }
        if path.is_some() && !listed {
            self.unlisted
                .entry(user.to_owned())
                .or_default()
                .insert(project.to_owned());
        } else if let Some(unlisted) = self.unlisted.get_mut(user) {
            unlisted.remove(project);
        }
        self.accounts = accounts;
        let written = self.saver.save_confirmed(bytes);
        Ok(async move {
            if written.await {
                Ok(())
            } else {
                Err(Error::Busy)
            }
        })
    }

    pub(crate) fn retain(&mut self, user: &str, present: &BTreeSet<String>) {
        let Some(folders) = self.accounts.get_mut(user) else {
            return;
        };
        let unlisted = self.unlisted.get_mut(user);
        let before = folders.len();
        folders.retain(|id, _| {
            present.contains(id) || unlisted.as_ref().is_some_and(|new| new.contains(id))
        });
        if let Some(unlisted) = unlisted {
            unlisted.retain(|id| !present.contains(id));
        }
        if folders.len() != before {
            self.saver.save_json(&self.accounts);
        }
    }

    pub(crate) async fn saved(&self) {
        self.saver.saved().await;
    }
}

pub(crate) struct Recent {
    folders: Vec<String>,
    saver: Saver,
}

impl Recent {
    pub(crate) fn load(data_root: &Path) -> Self {
        let (saved, saver) = Saver::load::<Vec<String>>(data_root.join(FILE), "the recent folders");
        let mut folders = Vec::new();
        append_unique(&mut folders, saved);
        Self { folders, saver }
    }

    pub(crate) fn remember(&mut self, folder: &str) {
        if self.folders.first().is_some_and(|first| first == folder)
            || directory(folder, "folder").is_err()
        {
            return;
        }
        self.folders.retain(|known| known != folder);
        self.folders.insert(0, folder.to_owned());
        self.folders.truncate(RECENT);
        self.saver.save_json(&self.folders);
    }

    pub(crate) async fn saved(&self) {
        self.saver.saved().await;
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
        if !recent.contains(&folder) && directory(&folder, "folder").is_ok() {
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

pub(crate) fn unreadable(error: &std::io::Error) -> Error {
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
