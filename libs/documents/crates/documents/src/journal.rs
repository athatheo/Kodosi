use std::{
    collections::HashMap,
    io::{self, Write as _},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use document::{Hash, Restored, Rev, Seq};
use serde::{Deserialize, Serialize};

use crate::memory::{self, Memory};

const ORIGINAL: &str = "original";
const RECORDS: &str = "records";
const META: &str = "meta.json";
const CHANGE: u8 = 0;
const SAVED: u8 = 1;
const HEADER: usize = 1 + 4;
const ORPHANED_UNSAVED_KEPT: Duration = Duration::from_hours(24 * 14);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    path: PathBuf,
    epoch: u64,
    first_rev: Rev,
    seqs: HashMap<String, Seq>,
}

pub(crate) struct Found {
    pub original: Vec<u8>,
    pub restored: Restored,
    pub records: Vec<Vec<u8>>,
    pub saved_hash: Option<Hash>,
    pub whole: u64,
}

pub(crate) struct Journal {
    folder: PathBuf,
    records: Option<std::fs::File>,
    bytes: u64,
}

pub(crate) fn private_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn open_records(folder: &Path) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(RECORDS))
}

fn discard(folder: &Path) -> io::Result<()> {
    // No log means the journal is retired. Leave both files intact if
    // the log is locked, so a retry can still read the accepted edits.
    for name in [RECORDS, META] {
        if let Err(problem) = std::fs::remove_file(folder.join(name))
            && problem.kind() != io::ErrorKind::NotFound
        {
            return Err(problem);
        }
    }
    match std::fs::remove_dir_all(folder) {
        Err(problem) if problem.kind() != io::ErrorKind::NotFound => Err(problem),
        _ => Ok(()),
    }
}

pub(crate) fn write_replacing(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("new");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_data()?;
    std::fs::rename(&temporary, path)
}

impl Journal {
    pub(crate) fn start(
        folder: &Path,
        path: &Path,
        file: &[u8],
        epoch: u64,
        first_rev: Rev,
        seqs: HashMap<String, Seq>,
    ) -> io::Result<Self> {
        discard(folder)?;
        private_folder(folder)?;
        write_replacing(&folder.join(ORIGINAL), file)?;
        let meta = Meta {
            path: path.to_owned(),
            epoch,
            first_rev,
            seqs,
        };
        write_replacing(&folder.join(META), &serde_json::to_vec(&meta)?)?;
        Self::resume(folder, 0)
    }

    pub(crate) fn find(folder: &Path, path: &Path) -> io::Result<Option<Found>> {
        let Some(meta) = read_meta(folder)? else {
            return Ok(None);
        };
        if meta.path != path {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let original = std::fs::read(folder.join(ORIGINAL))?;
        let bytes = std::fs::read(folder.join(RECORDS))?;
        let mut records = Vec::new();
        let mut saved = Vec::new();
        let mut saved_hash = None;
        let whole = scan(&bytes, meta.first_rev, |record| {
            match record {
                Record::Change { body, .. } => records.push(body.to_vec()),
                Record::Saved { rev, hash } => {
                    saved.push(rev);
                    saved_hash = Some(hash);
                }
            }
            Ok(())
        })?;
        Ok(Some(Found {
            whole: whole as u64,
            original,
            restored: Restored {
                epoch: meta.epoch,
                first_rev: meta.first_rev,
                seqs: meta.seqs,
                saved,
            },
            records,
            saved_hash,
        }))
    }

    pub(crate) fn resume(folder: &Path, whole: u64) -> io::Result<Self> {
        let file = open_records(folder)?;
        if file.metadata()?.len() > whole {
            // Windows needs a write handle to truncate the incomplete tail.
            std::fs::OpenOptions::new()
                .write(true)
                .open(folder.join(RECORDS))?
                .set_len(whole)?;
        }
        Ok(Self {
            folder: folder.to_owned(),
            records: Some(file),
            bytes: whole,
        })
    }

    fn record(&mut self, kind: u8, body: &[u8]) -> io::Result<()> {
        let length = u32::try_from(body.len()).map_err(io::Error::other)?;
        let mut record = Vec::with_capacity(HEADER + body.len());
        record.push(kind);
        record.extend_from_slice(&length.to_be_bytes());
        record.extend_from_slice(body);
        if let Some(records) = &mut self.records {
            records.write_all(&record)?;
        }
        self.bytes += record.len() as u64;
        Ok(())
    }

    pub(crate) fn append(&mut self, change: &[u8]) -> io::Result<()> {
        self.record(CHANGE, change)
    }

    pub(crate) fn sync(&self) -> io::Result<()> {
        self.records
            .as_ref()
            .map_or(Ok(()), std::fs::File::sync_data)
    }

    pub(crate) fn saved(&mut self, rev: Rev, hash: &Hash) -> io::Result<()> {
        let mut body = rev.to_be_bytes().to_vec();
        body.extend_from_slice(hash);
        self.record(SAVED, &body)?;
        self.sync()
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(crate) fn remove(&mut self) {
        self.records = None;
        if let Err(problem) = discard(&self.folder) {
            tracing::warn!(%problem, "a journal did not go away completely");
        }
    }
}

fn read_meta(folder: &Path) -> io::Result<Option<Meta>> {
    // A log is created last and removed first. Metadata alone may hold
    // older client sequences than the ones already saved on clean close.
    let records = match std::fs::metadata(folder.join(RECORDS)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let bytes = match std::fs::read(folder.join(META)) {
        Err(error) if records.len() == 0 && error.kind() == io::ErrorKind::NotFound => {
            return Ok(None);
        }
        result => result?,
    };
    match serde_json::from_slice(&bytes) {
        Ok(meta) => Ok(Some(meta)),
        Err(_) if records.len() == 0 => Ok(None),
        Err(error) => Err(error.into()),
    }
}

enum Record<'a> {
    Change { rev: Rev, body: &'a [u8] },
    Saved { rev: Rev, hash: Hash },
}

fn next_record(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&[kind, a, b, c, d], tail) = bytes.split_first_chunk::<HEADER>()?;
    let length = u32::from_be_bytes([a, b, c, d]) as usize;
    let (body, tail) = tail.split_at_checked(length)?;
    Some((kind, body, tail))
}

// Only an incomplete tail can be left by an interrupted write.
fn scan(
    bytes: &[u8],
    first: Rev,
    mut visit: impl FnMut(Record<'_>) -> io::Result<()>,
) -> io::Result<usize> {
    let mut rest = bytes;
    let mut rev = first;
    let mut saved = first;
    let invalid = io::ErrorKind::InvalidData;
    while let Some((kind, body, tail)) = next_record(rest) {
        match kind {
            CHANGE => {
                rev = rev.checked_add(1).ok_or(invalid)?;
                visit(Record::Change { rev, body })?;
            }
            SAVED => {
                let (stamp, hash) = body.split_first_chunk::<8>().ok_or(invalid)?;
                let stamp = Rev::from_be_bytes(*stamp);
                if !(saved..=rev).contains(&stamp) {
                    return Err(invalid.into());
                }
                saved = stamp;
                visit(Record::Saved {
                    rev: saved,
                    hash: Hash::try_from(hash).map_err(|_| invalid)?,
                })?;
            }
            _ => return Err(invalid.into()),
        }
        rest = tail;
    }
    Ok(bytes.len() - rest.len())
}

#[derive(Deserialize)]
struct ChangeHead {
    rev: Rev,
    client: String,
    seq: Seq,
}

struct Summary {
    rev: Rev,
    saved_rev: Rev,
    saved_hash: Option<Hash>,
    whole: usize,
}

fn summarize(bytes: &[u8], first: Rev, seqs: &mut HashMap<String, Seq>) -> io::Result<Summary> {
    let mut rev = first;
    let mut saved_rev = first;
    let mut saved_hash = None;
    let whole = scan(bytes, first, |record| {
        match record {
            Record::Change {
                rev: expected,
                body,
            } => {
                let changed: ChangeHead = serde_json::from_slice(body)?;
                if changed.rev != expected {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                rev = changed.rev;
                if changed.seq > 0 {
                    seqs.insert(changed.client, changed.seq);
                }
            }
            Record::Saved { rev, hash } => {
                saved_rev = rev;
                saved_hash = Some(hash);
            }
        }
        Ok(())
    })?;
    Ok(Summary {
        rev,
        saved_rev,
        saved_hash,
        whole,
    })
}

// A close interrupted after deleting meta.json can leave a fully saved
// log. Only retire it when both the file and the durable receipts agree.
pub(crate) fn already_saved(
    folder: &Path,
    hash: Hash,
    known: &HashMap<String, Seq>,
) -> io::Result<bool> {
    if folder.join(META).try_exists()? || !folder.join(ORIGINAL).is_file() {
        return Ok(false);
    }
    let bytes = std::fs::read(folder.join(RECORDS))?;
    let Some((CHANGE, body, _)) = next_record(&bytes) else {
        return Ok(false);
    };
    let first: ChangeHead = serde_json::from_slice(body)?;
    let Some(base) = first.rev.checked_sub(1) else {
        return Ok(false);
    };
    let mut seqs = HashMap::new();
    let summary = summarize(&bytes, base, &mut seqs)?;
    Ok(summary.whole == bytes.len()
        && summary.rev == summary.saved_rev
        && summary.saved_hash == Some(hash)
        && !seqs.is_empty()
        && seqs
            .iter()
            .all(|(client, seq)| known.get(client) == Some(seq)))
}

enum Inspection {
    Keep,
    Discard,
    Clean {
        path: PathBuf,
        seqs: HashMap<String, Seq>,
    },
}

pub(crate) fn sweep(state_folder: &Path, memory: &Memory) {
    sweep_at(state_folder, memory, SystemTime::now());
}

fn sweep_at(state_folder: &Path, memory: &Memory, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(state_folder) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let folder = entry.path();
        match inspect(&folder, now) {
            Inspection::Keep => {}
            Inspection::Discard => {
                if let Err(problem) = discard(&folder) {
                    tracing::warn!(%problem, "an orphaned journal did not go away");
                }
            }
            Inspection::Clean { path, seqs } => {
                if seqs.is_empty() {
                    if let Err(problem) = discard(&folder) {
                        tracing::warn!(%problem, "a clean journal did not go away");
                    }
                    continue;
                }
                let before = memory.recall(&path);
                let clients = memory::remembered(&before, seqs);
                match memory.keep(&path, clients) {
                    Ok(()) => {
                        if let Err(problem) = discard(&folder) {
                            tracing::warn!(%problem, "a clean journal did not go away");
                        }
                    }
                    Err(problem) => {
                        tracing::warn!(%problem, "the journal stays, as only it knows what the document took");
                    }
                }
            }
        }
    }
}

fn inspect(folder: &Path, now: SystemTime) -> Inspection {
    let meta = match read_meta(folder) {
        Ok(Some(meta)) => meta,
        Ok(None) => return Inspection::Discard,
        Err(_) => return Inspection::Keep,
    };
    let Ok(bytes) = std::fs::read(folder.join(RECORDS)) else {
        return Inspection::Keep;
    };
    if !folder.join(ORIGINAL).is_file() {
        return Inspection::Keep;
    }
    let mut seqs = meta.seqs;
    let Ok(summary) = summarize(&bytes, meta.first_rev, &mut seqs) else {
        return Inspection::Keep;
    };
    if summary.rev == summary.saved_rev {
        return Inspection::Clean {
            path: meta.path,
            seqs,
        };
    }
    match std::fs::metadata(&meta.path) {
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => {
            let expired = journal_modified(folder).is_some_and(|modified| {
                now.duration_since(modified)
                    .is_ok_and(|age| age >= ORPHANED_UNSAVED_KEPT)
            });
            if expired {
                Inspection::Discard
            } else {
                Inspection::Keep
            }
        }
        _ => Inspection::Keep,
    }
}

fn journal_modified(folder: &Path) -> Option<SystemTime> {
    [RECORDS, META]
        .into_iter()
        .filter_map(|name| std::fs::metadata(folder.join(name)).ok()?.modified().ok())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_cleanup_does_not_roll_back_acknowledgements() {
        let root = tempfile::tempdir().unwrap();
        let path = Path::new("/files/a.docx");
        let folder = root.path().join("one");
        let memory = Memory::new(root.path().to_owned());
        let before = HashMap::from([("ana".to_owned(), 1)]);
        let mut journal = Journal::start(&folder, path, b"file", 7, 0, before).unwrap();
        journal
            .append(br#"{"rev":1,"client":"ana","seq":2,"body":[]}"#)
            .unwrap();
        journal.saved(1, &[9; 32]).unwrap();
        drop(journal);
        let after = HashMap::from([("ana".to_owned(), 2)]);
        memory
            .keep(path, memory::remembered(&HashMap::new(), after.clone()))
            .unwrap();

        std::fs::remove_file(folder.join(RECORDS)).unwrap();
        sweep(root.path(), &memory);
        assert_eq!(memory::seqs_of(&memory.recall(path)), after);
    }

    #[test]
    fn a_journal_comes_back_with_its_changes_and_saves() {
        let state = tempfile::tempdir().unwrap();
        let folder = state.path().join("one");
        let path = Path::new("/files/a.docx");
        let mut journal = Journal::start(&folder, path, b"file", 7, 0, HashMap::new()).unwrap();
        journal.append(b"change one").unwrap();
        journal.saved(1, &[9; 32]).unwrap();
        journal.append(b"change two").unwrap();
        journal.sync().unwrap();
        drop(journal);

        let found = Journal::find(&folder, path).unwrap().unwrap();
        assert_eq!(found.original, b"file");
        assert_eq!(found.restored.epoch, 7);
        assert_eq!(found.restored.saved, [1]);
        assert_eq!(found.saved_hash, Some([9; 32]));
        assert_eq!(
            found.records,
            [b"change one".to_vec(), b"change two".to_vec()]
        );
    }

    #[test]
    fn a_torn_change_or_save_keeps_every_complete_record_and_allows_new_edits() {
        let state = tempfile::tempdir().unwrap();
        let folder = state.path().join("one");
        let path = Path::new("/files/a.docx");
        let mut journal = Journal::start(&folder, path, b"file", 7, 0, HashMap::new()).unwrap();
        journal.append(b"whole").unwrap();
        let first = journal.bytes() as usize;
        journal.append(b"second").unwrap();
        let second = journal.bytes() as usize;
        journal.saved(2, &[9; 32]).unwrap();
        drop(journal);

        let records = folder.join(RECORDS);
        let bytes = std::fs::read(&records).unwrap();
        for cut in 0..=bytes.len() {
            std::fs::write(&records, &bytes[..cut]).unwrap();
            let mut expected = Vec::new();
            if cut >= first {
                expected.push(b"whole".to_vec());
            }
            if cut >= second {
                expected.push(b"second".to_vec());
            }
            let found = Journal::find(&folder, path).unwrap().unwrap();
            let mut journal = Journal::resume(&folder, found.whole).unwrap();
            assert_eq!(found.records, expected, "cut {cut}");
            assert_eq!(found.saved_hash, (cut == bytes.len()).then_some([9; 32]));
            journal.append(b"next").unwrap();
            drop(journal);
            expected.push(b"next".to_vec());
            let reopened = Journal::find(&folder, path).unwrap().unwrap();
            assert_eq!(reopened.records, expected, "cut {cut}");
        }
    }

    #[test]
    fn an_impossible_save_is_preserved_even_if_later_changes_reach_its_revision() {
        let state = tempfile::tempdir().unwrap();
        let folder = state.path().join("one");
        let path = Path::new("/files/a.docx");
        let mut journal = Journal::start(&folder, path, b"file", 7, 0, HashMap::new()).unwrap();
        journal.saved(1, &[9; 32]).unwrap();
        journal
            .append(br#"{"rev":1,"client":"ana","seq":4,"body":[]}"#)
            .unwrap();
        journal.sync().unwrap();
        drop(journal);
        let before = std::fs::read(folder.join(RECORDS)).unwrap();

        assert!(matches!(
            inspect(&folder, SystemTime::now()),
            Inspection::Keep
        ));
        assert!(Journal::find(&folder, path).is_err());
        assert_eq!(std::fs::read(folder.join(RECORDS)).unwrap(), before);
    }

    #[cfg(unix)]
    fn stuck(folder: &Path, name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let stuck = folder.join(name);
        std::fs::create_dir(&stuck).unwrap();
        std::fs::write(stuck.join("left"), b"").unwrap();
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o500)).unwrap();
        stuck
    }

    #[cfg(unix)]
    fn loose(stuck: &Path) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(stuck, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_new_journal_never_takes_the_records_of_one_that_would_not_go() {
        let state = tempfile::tempdir().unwrap();
        let folder = state.path().join("one");
        let path = Path::new("/files/a.docx");
        let mut journal = Journal::start(&folder, path, b"file", 7, 0, HashMap::new()).unwrap();
        journal.append(b"change").unwrap();
        journal.sync().unwrap();
        drop(journal);
        let stuck = stuck(&folder, "pc");
        drop(Journal::start(
            &folder,
            path,
            b"saved",
            8,
            1,
            HashMap::new(),
        ));
        let found = Journal::find(&folder, path).unwrap();
        loose(&stuck);
        assert!(found.is_none_or(|found| found.records.is_empty()));
    }

    #[test]
    fn sweep_drops_clean_and_expired_journals_but_keeps_unsaved_edits() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let memory = Memory::new(state.clone());

        let existing = root.path().join("live.docx");
        std::fs::write(&existing, b"live").unwrap();
        let gone_unedited = root.path().join("gone-unedited.pdf");
        let gone_saved = root.path().join("gone-saved.pdf");
        let gone_unsaved = root.path().join("gone-unsaved.pdf");
        let change_one =
            br#"{"rev":1,"author":"Ana","client":"ana","seq":4,"body":["a","b"]}"#.as_slice();

        let unedited = state.join("unedited");
        drop(Journal::start(&unedited, &gone_unedited, b"pdf", 1, 0, HashMap::new()).unwrap());

        let saved = state.join("saved");
        let mut journal =
            Journal::start(&saved, &gone_saved, b"pdf", 2, 0, HashMap::new()).unwrap();
        journal.append(change_one).unwrap();
        journal.saved(1, &[7; 32]).unwrap();
        drop(journal);

        let gap = state.join("gap");
        let mut journal = Journal::start(&gap, &existing, b"old", 5, 1, HashMap::new()).unwrap();
        journal.append(change_one).unwrap();
        drop(journal);

        let orphan = state.join("orphan");
        std::fs::create_dir_all(&orphan).unwrap();
        std::fs::write(orphan.join(RECORDS), change_one).unwrap();

        let broken = state.join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join(META), b"{}").unwrap();

        let live_unsaved = state.join("live-unsaved");
        let mut journal =
            Journal::start(&live_unsaved, &existing, b"live", 3, 0, HashMap::new()).unwrap();
        journal.append(change_one).unwrap();
        drop(journal);

        let missing_unsaved = state.join("missing-unsaved");
        let mut journal = Journal::start(
            &missing_unsaved,
            &gone_unsaved,
            b"pdf",
            4,
            0,
            HashMap::new(),
        )
        .unwrap();
        journal.append(change_one).unwrap();
        drop(journal);

        let now = SystemTime::now();
        sweep_at(&state, &memory, now);
        assert!(!unedited.exists());
        assert!(!saved.exists());
        assert!(!broken.exists());
        assert!(gap.exists());
        assert!(Journal::find(&orphan, &existing).is_err());
        assert_eq!(std::fs::read(orphan.join(RECORDS)).unwrap(), change_one);
        assert!(live_unsaved.exists());
        assert!(missing_unsaved.exists());
        assert_eq!(
            memory::seqs_of(&memory.recall(&gone_saved)).get("ana"),
            Some(&4)
        );

        let expiry = journal_modified(&missing_unsaved).unwrap() + ORPHANED_UNSAVED_KEPT;
        for time in [
            expiry - Duration::from_nanos(1),
            expiry,
            expiry + Duration::from_secs(60),
        ] {
            sweep_at(&state, &memory, time);
            assert!(live_unsaved.exists());
            assert_eq!(missing_unsaved.exists(), time < expiry);
            assert_eq!(
                memory::seqs_of(&memory.recall(&gone_saved)).get("ana"),
                Some(&4)
            );
        }
    }
}
