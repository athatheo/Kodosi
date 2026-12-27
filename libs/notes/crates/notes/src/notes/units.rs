use std::{collections::BTreeSet, io};

use super::Notes;
use crate::{book::Unit, chunks, store::Replica};

impl Notes {
    /// The unit as it is, or a blank one if a notebook can have one of that name.
    pub(super) fn replica(&self, name: &str) -> Option<Replica> {
        let known = self.units.get(name).cloned();
        known.or_else(|| Unit::blank(name).map(Replica::new))
    }

    /// The disk has it before anybody else.
    pub(super) fn keep(&mut self, name: &str, replica: Replica) -> io::Result<()> {
        self.store.keep(name, &replica)?;
        self.units.insert(name.to_owned(), replica);
        Ok(())
    }

    /// Keeps what was written here and has to go to the other devices. Answers with the blocks of
    /// ink that it named before, for `retire`.
    pub(super) fn write(
        &mut self,
        name: &str,
        mut next: Replica,
        local: Unit,
    ) -> io::Result<BTreeSet<String>> {
        let old = chunks::referenced(&next);
        if !next.dirty {
            next.base = (next.version > 0).then(|| next.local.clone());
        }
        next.local = local;
        next.dirty = true;
        self.keep(name, next)?;
        self.refused.remove(name);
        self.wrote = true;
        Ok(old)
    }

    /// Puts a long tail of ink into blocks of its own, which are on the disk before the unit that names them.
    pub(super) fn archive(&mut self, unit: &mut Unit, previous: &[&Unit]) -> io::Result<()> {
        for (name, block) in chunks::archive(unit, previous, &self.units)? {
            if self.units.contains_key(&name) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "duplicate ink block",
                ));
            }
            let mut replica = Replica::new(block);
            replica.dirty = true;
            self.keep(&name, replica)?;
        }
        Ok(())
    }

    pub(super) fn references(&self, block: &str) -> bool {
        self.units
            .values()
            .any(|replica| chunks::references(replica).any(|name| name == block))
    }

    /// Release ink and attachments for a page that failed to save.
    pub(super) fn discard_unattached(&mut self) -> io::Result<()> {
        if self.store.unread() != 0 {
            return Ok(());
        }
        let here_only = self.units.iter().filter(|(_, unit)| unit.never_sent());
        let names: BTreeSet<_> = here_only.map(|(name, _)| name.clone()).collect();
        let files = names.iter().filter_map(|name| name.strip_prefix("file:"));
        self.drop_files(files.map(str::to_owned).collect::<Vec<_>>())?;
        self.retire(names)
    }

    /// Lets go of the blocks that no page names any more, in any of its states.
    pub(super) fn retire(&mut self, mut blocks: BTreeSet<String>) -> io::Result<()> {
        for replica in self.units.values() {
            if blocks.is_empty() {
                return Ok(());
            }
            for name in chunks::references(replica) {
                blocks.remove(name);
            }
        }
        for name in blocks {
            if matches!(self.units.get(&name), Some(r) if matches!(r.local, Unit::Ink { .. })) {
                self.clear(&name)?;
            }
        }
        Ok(())
    }

    /// Forgets a unit that only this device knows. The other devices see that one of theirs is blank now.
    pub(super) fn clear(&mut self, name: &str) -> io::Result<()> {
        let (Some(replica), Some(blank)) = (self.units.get(name), Unit::blank(name)) else {
            return Ok(());
        };
        if replica.never_sent() {
            self.store.forget(name)?;
            self.units.remove(name);
        } else if !replica.local.is_blank() {
            let cleared = Replica {
                local: blank,
                base: None,
                dirty: true,
                ..replica.clone()
            };
            self.keep(name, cleared)?;
            self.wrote = true;
        }
        self.refused.remove(name);
        Ok(())
    }
}
