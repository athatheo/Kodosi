use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use document::Seq;
use serde::{Deserialize, Serialize};

use crate::journal::{private_folder, write_replacing};

const FILE: &str = "taken.json";
const MOST_QUIET_CLOSES: u32 = 32;
const MOST_CLIENTS: usize = 256;
const MOST_DOCUMENTS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Remembered {
    seq: Seq,
    quiet: u32,
}

pub(crate) fn remembered(
    before: &HashMap<String, Remembered>,
    seqs: HashMap<String, Seq>,
) -> HashMap<String, Remembered> {
    let mut clients: Vec<(String, Remembered)> = seqs
        .into_iter()
        .filter_map(|(client, seq)| {
            let quiet = before
                .get(&client)
                .filter(|old| old.seq == seq)
                .map_or(0, |old| old.quiet + 1);
            (quiet <= MOST_QUIET_CLOSES).then_some((client, Remembered { seq, quiet }))
        })
        .collect();
    clients.sort_unstable_by_key(|(_, remembered)| remembered.quiet);
    clients.truncate(MOST_CLIENTS);
    clients.into_iter().collect()
}

pub(crate) fn seqs_of(clients: &HashMap<String, Remembered>) -> HashMap<String, Seq> {
    clients
        .iter()
        .map(|(client, remembered)| (client.clone(), remembered.seq))
        .collect()
}

#[derive(Default, Serialize, Deserialize)]
struct Closed {
    documents: Vec<ClosedDocument>,
}

#[derive(Serialize, Deserialize)]
struct ClosedDocument {
    path: PathBuf,
    clients: HashMap<String, Remembered>,
}

pub(crate) struct Memory {
    folder: PathBuf,
    lock: Mutex<()>,
}

impl Memory {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            lock: Mutex::default(),
        }
    }

    pub(crate) fn recall(&self, path: &Path) -> HashMap<String, Remembered> {
        let _held = self.held();
        self.read()
            .documents
            .into_iter()
            .find(|closed| closed.path == path)
            .map_or_default(|closed| closed.clients)
    }

    pub(crate) fn forget(&self, path: &Path) -> io::Result<()> {
        let _held = self.held();
        let mut closed = self.read();
        let known = closed.documents.len();
        closed.documents.retain(|closed| closed.path != path);
        if closed.documents.len() < known {
            self.write(&closed)?;
        }
        Ok(())
    }

    pub(crate) fn keep(&self, path: &Path, clients: HashMap<String, Remembered>) -> io::Result<()> {
        let _held = self.held();
        let mut closed = self.read();
        let known = closed.documents.len();
        closed.documents.retain(|closed| closed.path != path);
        if clients.is_empty() && closed.documents.len() == known {
            return Ok(());
        }
        if !clients.is_empty() {
            closed.documents.push(ClosedDocument {
                path: path.to_owned(),
                clients,
            });
        }
        let forgotten = closed.documents.len().saturating_sub(MOST_DOCUMENTS);
        closed.documents.drain(..forgotten);
        self.write(&closed)
    }

    fn held(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read(&self) -> Closed {
        std::fs::read(self.folder.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn write(&self, closed: &Closed) -> io::Result<()> {
        let bytes = serde_json::to_vec(closed)?;
        private_folder(&self.folder)?;
        write_replacing(&self.folder.join(FILE), &bytes)
    }
}
