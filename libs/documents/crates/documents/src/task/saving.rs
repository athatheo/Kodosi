//! How a document gets into its file, what another program wrote there meanwhile, and the journal
//! that keeps every edit until the file has it.

use std::io;

use document::{ClosedReason, Effect, Input};
use tokio::time::Instant;

use super::{Disk, Log, OUTSIDE, RETRY_SAVE, Task, new_epoch};
use crate::{
    disk::{self, Stamp, hash_of},
    journal::Journal,
    memory,
};

impl Task {
    pub(super) fn writable_log(&mut self) -> io::Result<&mut Journal> {
        if let Log::Fresh(epoch) = self.journal {
            let journal = Journal::start(
                &self.folder,
                &self.path,
                self.disk.file()?,
                epoch,
                0,
                memory::seqs_of(&self.remembered),
                Default::default(),
            )?;
            self.journal = Log::Active(journal);
            self.memory.forget(&self.path)?;
        }
        match &mut self.journal {
            Log::Active(journal) => Ok(journal),
            _ => Err(io::Error::other("the journal is unavailable")),
        }
    }

    pub(super) fn rotate_if_needed(&mut self) -> io::Result<()> {
        if self.retry_at.is_none() && self.should_rotate() {
            self.save()?;
        }
        Ok(())
    }

    fn should_rotate(&self) -> bool {
        self.disk.stamp().is_some()
            && matches!(&self.journal, Log::Active(journal)
                if self.document.needs_seal() || journal.bytes() > document::MOST_HISTORY_BYTES)
    }

    pub(super) fn save(&mut self) -> io::Result<()> {
        if self.document.rev() != self.document.saved_rev() {
            let expected = match self.disk.stamp().filter(|stamp| stamp.current(&self.path)) {
                Some(stamp) => Some(stamp),
                None => self.refresh()?,
            };
            self.unsaved = None;
            let writable = match expected {
                Some(expected) => self.save_changes(expected)?,
                None => true,
            };
            if self.document.rev() != self.document.saved_rev() {
                let effects = self.document.step(Input::SaveWaits);
                self.send_all(effects);
                // Only another edit can make a revision fit that the file cannot take.
                self.retry_at = writable.then(|| Instant::now() + RETRY_SAVE);
                return Ok(());
            }
        }
        if self.should_rotate() {
            self.start_new_journal()?;
        }
        Ok(())
    }

    fn save_changes(&mut self, expected: Stamp) -> io::Result<bool> {
        for effect in self.document.save(self.disk.file()?) {
            match effect {
                Effect::Write { file, .. } => {
                    if !self.put(file, expected)? {
                        return Ok(true);
                    }
                }
                Effect::Unwritable(problem) => {
                    tracing::warn!(%problem, "an edited document stays unsaved");
                    return Ok(false);
                }
                _ => {}
            }
        }
        Ok(true)
    }

    /// Puts the document in its file. Says no if the disk does not let it now.
    fn put(&mut self, file: Vec<u8>, expected: Stamp) -> io::Result<bool> {
        match disk::replace(&self.path, file, expected) {
            Ok((file, stamp)) => self.is_saved(file, stamp).map(|()| true),
            Err(problem) => {
                tracing::debug!(%problem, "the save waits");
                Ok(false)
            }
        }
    }

    /// The file on the disk has everything that the document has.
    fn is_saved(&mut self, file: Vec<u8>, stamp: Stamp) -> io::Result<()> {
        let hash = hash_of(&file);
        self.disk = Disk::Current(file, stamp);
        self.refused = None;
        let rev = self.document.rev();
        let effects = self.document.step(Input::Saved { rev });
        self.run_effects(effects)?;
        self.unsaved = None;
        let rev = self.document.rev();
        self.writable_log()?.saved(rev, &hash)
    }

    /// Someone chose which version stays in the file. The other one goes beside it first, so none is
    /// lost whatever fails here, and the question stays until all of it is done.
    pub(super) fn settle(&mut self, mine: bool) -> io::Result<()> {
        let version = self.document.version(self.disk.file().ok()).pop();
        let (Some(Effect::Write { file: ours, .. }), Ok((theirs, stamp))) =
            (version, disk::read_file(&self.path))
        else {
            return Ok(());
        };
        let beside = if mine { &theirs } else { &ours };
        let name = match disk::put_beside(&self.path, beside) {
            Ok(name) => name,
            Err(problem) => {
                tracing::warn!(%problem, "no version could go beside the file");
                return Ok(());
            }
        };
        if mine {
            if !self.put(ours, stamp)? {
                return Ok(());
            }
        } else {
            let effects = self.document.step(Input::FileChanged {
                file: theirs.clone(),
                writer: OUTSIDE.to_owned(),
                whole: true,
            });
            if !effects.contains(&Effect::FileTaken) {
                return Ok(());
            }
            self.run_effects(effects)?;
            self.is_saved(theirs, stamp)?;
        }
        let effects = self.document.step(Input::Copied { name, mine });
        self.send_all(effects);
        Ok(())
    }

    fn start_new_journal(&mut self) -> io::Result<()> {
        let epoch = new_epoch()?;
        self.memory.keep(
            &self.path,
            memory::remembered(&self.remembered, self.document.seqs()),
        )?;
        self.journal = Log::Fresh(epoch);
        self.journal = Log::Active(Journal::start(
            &self.folder,
            &self.path,
            self.disk.file()?,
            epoch,
            self.document.rev(),
            self.document.seqs().clone(),
            self.document.file_ids(),
        )?);
        self.memory.forget(&self.path)?;
        let file = self.disk.file()?.to_vec();
        let effects = self.document.step(Input::Rebased { file, epoch });
        self.send_all(effects);
        Ok(())
    }

    pub(super) fn refresh(&mut self) -> io::Result<Option<Stamp>> {
        let refused = self
            .refused
            .filter(|(_, rev, _)| *rev == self.document.rev());
        if refused.is_some_and(|(stamp, ..)| stamp.current(&self.path)) {
            return Ok(None);
        }
        let (file, stamp) = match disk::read_file(&self.path) {
            Ok(found) => found,
            Err(problem) => {
                tracing::debug!(%problem, "waiting for the outside edit");
                return Ok(None);
            }
        };
        let changed = match &self.disk {
            Disk::Current(known, _) if *known == file => None,
            Disk::Current(..) => Some(hash_of(&file)),
            Disk::Expected(expected) => Some(hash_of(&file)).filter(|hash| hash != expected),
        };
        if let Some(digest) = changed {
            if refused.is_some_and(|(_, _, prior)| prior == digest) {
                self.refused = Some((stamp, self.document.rev(), digest));
                return Ok(None);
            }
            let effects = self.document.step(Input::FileChanged {
                file: file.clone(),
                writer: OUTSIDE.to_owned(),
                whole: false,
            });
            if !effects.contains(&Effect::FileTaken) {
                self.refused = Some((stamp, self.document.rev(), digest));
                self.send_all(effects);
                return Ok(None);
            }
            self.run_effects(effects)?;
        }
        self.refused = None;
        self.disk = Disk::Current(file, stamp);
        Ok(Some(stamp))
    }

    pub(super) fn finish(&mut self, reason: ClosedReason) -> io::Result<()> {
        if matches!(self.journal, Log::Active(_))
            && self.document.rev() == self.document.saved_rev()
            && !self
                .disk
                .stamp()
                .is_some_and(|stamp| stamp.current(&self.path))
            && self.refresh()?.is_none()
        {
            self.close_pipes(reason);
            return Ok(());
        }
        self.save()?;
        self.close_pipes(reason);
        self.remove_clean_journal();
        Ok(())
    }

    pub(super) fn remove_clean_journal(&mut self) {
        if self.document.rev() != self.document.saved_rev() {
            return;
        }
        let Log::Active(journal) = std::mem::replace(&mut self.journal, Log::Recovery) else {
            return;
        };
        let clients = memory::remembered(&self.remembered, self.document.seqs());
        match self.memory.keep(&self.path, clients) {
            Ok(()) => journal.remove(),
            Err(problem) => {
                tracing::warn!(%problem, "keeping the journal because it records which edits the document accepted");
            }
        }
    }
}
