//! The notebook as stored on this device: one file per unit, all in one folder.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::book::Unit;

/// This device's replica of one unit. `version` and `base` are the state the devices last agreed
/// on, and `local` is what the person sees. `base` is `None` when no such state exists yet, or
/// when `local` equals it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Replica {
    pub(crate) version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) base: Option<Unit>,
    pub(crate) local: Unit,
    pub(crate) dirty: bool,
    /// Pushes from this device whose outcome is unknown: it never learned whether the others
    /// accepted them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) unanswered: Vec<Unit>,
}

impl Replica {
    pub(crate) fn new(local: Unit) -> Self {
        Self {
            version: 0,
            base: None,
            local,
            dirty: false,
            unanswered: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Store {
    folder: PathBuf,
}

impl Store {
    pub(crate) fn open(folder: &Path) -> io::Result<(Self, BTreeMap<String, Replica>)> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(folder)?;
        let mut units = BTreeMap::new();
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(name) = name.strip_suffix(".json") else {
                continue;
            };
            // An unreadable file is treated as a unit this device never had: either the other
            // devices still have it, or the person writes it again.
            if let Ok(bytes) = fs::read(&path)
                && let Ok(replica) = serde_json::from_slice::<Replica>(&bytes)
            {
                units.insert(name.replacen('-', ":", 1), replica);
            }
        }
        Ok((
            Self {
                folder: folder.to_path_buf(),
            },
            units,
        ))
    }

    pub(crate) fn keep(&self, name: &str, replica: &Replica) -> io::Result<()> {
        let file = self
            .folder
            .join(format!("{}.json", name.replacen(':', "-", 1)));
        let fresh = file.with_extension("new");
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        io::Write::write_all(&mut options.open(&fresh)?, &serde_json::to_vec(replica)?)?;
        fs::rename(fresh, file)
    }
}
