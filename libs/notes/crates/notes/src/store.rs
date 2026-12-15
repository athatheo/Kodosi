use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::book::Unit;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub(crate) leaf: String,
    pub(crate) view: String,
    pub(crate) seq: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Replica {
    pub(crate) version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) base: Option<Unit>,
    pub(crate) local: Unit,
    pub(crate) dirty: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) unanswered: Vec<Unit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) receipts: Vec<Receipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) waiting: Option<(u64, Unit)>,
}

impl Replica {
    pub(crate) fn new(local: Unit) -> Self {
        Self {
            version: 0,
            base: None,
            local,
            dirty: false,
            unanswered: Vec::new(),
            receipts: Vec::new(),
            waiting: None,
        }
    }

    pub(crate) fn record(&mut self, receipt: Receipt) {
        self.receipts
            .retain(|r| r.leaf != receipt.leaf || r.view != receipt.view);
        if self.receipts.len() >= 64 {
            self.receipts.remove(0);
        }
        self.receipts.push(receipt);
    }
}

#[derive(Debug)]
pub(crate) struct Store {
    folder: PathBuf,
    unread: BTreeSet<String>,
}

impl Store {
    pub(crate) fn open(folder: &Path) -> io::Result<(Self, BTreeMap<String, Replica>)> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(folder)?;
        let mut units = BTreeMap::new();
        let mut unread = BTreeSet::new();
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if path.extension().is_some_and(|kind| kind == FRESH) {
                drop(fs::remove_file(&path));
                continue;
            }
            let Some(name) = name.strip_suffix(".json") else {
                continue;
            };
            let name = name.replacen('-', ":", 1);
            if let Ok(bytes) = fs::read(&path)
                && let Ok(replica) = serde_json::from_slice::<Replica>(&bytes)
            {
                units.insert(name, replica);
            } else {
                unread.insert(name);
            }
        }
        Ok((
            Self {
                folder: folder.to_path_buf(),
                unread,
            },
            units,
        ))
    }

    /// The count of the files that this version could not read. Each stays where it is, so that a
    /// version that can read it finds it again.
    pub(crate) fn unread(&self) -> usize {
        self.unread.len()
    }

    pub(crate) fn keep(&mut self, name: &str, replica: &Replica) -> io::Result<()> {
        let file = self
            .folder
            .join(format!("{}.json", name.replacen(':', "-", 1)));
        if self.unread.contains(name) {
            // A file that could not be read may be the only copy of its note, so a save under its
            // name moves it aside first.
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            fs::rename(&file, file.with_extension(format!("{since}.{UNREAD}")))?;
            self.unread.remove(name);
        }
        let fresh = file.with_extension(FRESH);
        let kept = write_synced(&fresh, &serde_json::to_vec(replica)?)
            .and_then(|()| fs::rename(&fresh, &file));
        if kept.is_err() {
            drop(fs::remove_file(&fresh));
        }
        kept?;
        sync_folder(&self.folder)
    }

    pub(crate) fn forget(&self, name: &str) -> io::Result<()> {
        fs::remove_file(
            self.folder
                .join(format!("{}.json", name.replacen(':', "-", 1))),
        )
    }
}

const FRESH: &str = "new";
const UNREAD: &str = "unreadable";

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    io::Write::write_all(&mut file, bytes)?;
    file.sync_all()
}

fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(unix) {
        fs::File::open(folder)?.sync_all()
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_moves_an_unreadable_note_aside_and_does_not_replace_it() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("pages.json"), b"not a note").unwrap();
        let (mut store, units) = Store::open(folder.path()).unwrap();
        assert!(units.is_empty());
        assert_eq!(store.unread(), 1);

        store
            .keep("pages", &Replica::new(Unit::blank("pages").unwrap()))
            .unwrap();

        let aside = fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|kind| kind == UNREAD))
            .unwrap();
        assert_eq!(fs::read(aside).unwrap(), b"not a note");
        let (reopened, units) = Store::open(folder.path()).unwrap();
        assert!(units.contains_key("pages"));
        assert_eq!(reopened.unread(), 0);
    }
}
