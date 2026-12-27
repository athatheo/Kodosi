//! Unsaved source stays on the viewing device. It never travels through the
//! session's shared canvas, agent commands or repository worker.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{ConnectionState, Error, Result, Runtime, Saver, Session, SessionEntry, continues};
use crate::{
    clock::now_ms,
    protocol::{CodeDraft, Reply},
    saver::read_json,
};

// A source file may itself fill the entire chat draft budget. Keep a separate
// file and never evict a different session to make room.
const MOST_BYTES: usize = 16 * 1024 * 1024;
const RETENTION_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Owner {
    account: Option<String>,
    session: Session,
}

#[derive(Serialize, Deserialize)]
struct Copy {
    owner: Owner,
    draft: CodeDraft,
    /// Zero while its session owns the copy. A user must explicitly
    /// claim an orphan before another session can read its text.
    closed: u64,
}

pub(super) struct Copies {
    path: PathBuf,
    saver: Option<Saver>,
    copies: Vec<Copy>,
}

impl Runtime {
    fn code_owner(&self, id: &str, run: &str) -> Result<Owner> {
        let entry = self
            .entry(crate::ids::parse_id(id)?)
            .filter(|entry| {
                entry.incarnation_id == run
                    && !entry.dosi
                    && !entry.hidden
                    && entry.connection_state != ConnectionState::Blocked
            })
            .ok_or(Error::Stale)?;
        Ok(Owner {
            account: self.scope.user.clone(),
            session: Self::draft_session(entry)?,
        })
    }

    /// The desktop asks for one private list when it has received all sessions.
    /// No draft state is advertised to other clients of the session list.
    pub(in crate::runtime) fn sessions_with_code_drafts(&self) -> Vec<String> {
        self.drafts
            .code
            .copies
            .iter()
            .filter(|copy| copy.closed == 0 && copy.owner.account == self.scope.user)
            .filter_map(|copy| {
                let session = &copy.owner.session;
                let entry = self.entry(crate::ids::parse_id(&session.id).ok()?)?;
                if entry.dosi || entry.hidden || entry.connection_state == ConnectionState::Blocked
                {
                    return None;
                }
                (Self::draft_session(entry).ok().as_ref() == Some(session))
                    .then(|| session.id.clone())
            })
            .collect()
    }

    pub(in crate::runtime) fn absent_code_drafts(&mut self, entries: &[SessionEntry]) {
        if self.drafts.code.copies.is_empty() || !self.lists_all() {
            return;
        }
        let mut changed = false;
        for copy in &mut self.drafts.code.copies {
            if copy.closed == 0
                && copy.owner.account == self.scope.user
                && !entries
                    .iter()
                    .any(|entry| entry.id == copy.owner.session.id)
            {
                copy.closed = now_ms();
                changed = true;
            }
        }
        if changed {
            self.drafts.code.save();
        }
    }

    pub(in crate::runtime) fn code_draft(&self, id: &str, run: &str) -> Result<Option<CodeDraft>> {
        let owner = self.code_owner(id, run)?;
        Ok(self
            .drafts
            .code
            .copies
            .iter()
            .find(|item| item.owner == owner && item.closed == 0)
            .map(|item| item.draft.clone()))
    }

    /// Only offer a name. The claim rechecks the original owner, checkout and
    /// the receiving slot, which another page could have filled meanwhile.
    pub(in crate::runtime) fn recover_code_draft(
        &mut self,
        id: &str,
        run: &str,
        root: &str,
        claim: Option<&str>,
        discard: bool,
    ) -> Result<Reply> {
        let owner = self.code_owner(id, run)?;
        let store = &mut self.drafts.code;
        store.prune(now_ms());
        let target = &owner.session;
        if store.copies.iter().any(|copy| copy.owner == owner) {
            return Err(Error::Stale);
        }
        let newest = store
            .copies
            .iter()
            .enumerate()
            .filter(|(_, copy)| {
                let from = &copy.owner.session;
                copy.closed > 0
                    && copy.owner.account == owner.account
                    && from.id != target.id
                    && from.kind == target.kind
                    && from.owner == target.owner
                    && from.host == target.host
                    && copy.draft.root == root
            })
            .max_by_key(|(_, copy)| copy.closed);
        let Some(claim) = claim else {
            return Ok(Reply::CodeRecovery {
                id: newest.map(|(_, copy)| copy.owner.session.id.clone()),
                path: newest.map(|(_, copy)| copy.draft.path.clone()),
                draft: None,
            });
        };
        let (index, _) = newest
            .filter(|(_, copy)| copy.owner.session.id == claim)
            .ok_or(Error::Stale)?;
        let mut copy = store.copies.swap_remove(index);
        let draft = if discard {
            None
        } else {
            copy.owner = owner;
            copy.closed = 0;
            let draft = copy.draft.clone();
            store.copies.push(copy);
            Some(draft)
        };
        store.save();
        Ok(Reply::CodeRecovery {
            id: None,
            path: None,
            draft,
        })
    }

    pub(in crate::runtime) fn keep_code_draft(
        &mut self,
        id: &str,
        run: &str,
        draft: Option<&CodeDraft>,
    ) -> Result<()> {
        let owner = self.code_owner(id, run)?;
        let store = &mut self.drafts.code;
        store.prune(now_ms());
        let old = store
            .copies
            .iter()
            .position(|item| item.owner == owner && item.closed == 0);
        if old.map(|i| &store.copies[i].draft) == draft {
            return Ok(());
        }
        let before = old.map(|i| store.copies.swap_remove(i));
        if let Some(draft) = draft {
            store.copies.push(Copy {
                owner,
                draft: draft.clone(),
                closed: 0,
            });
        }
        if !store.save() {
            if draft.is_some() {
                store.copies.pop();
            }
            store.copies.extend(before);
            return Err(Error::Busy);
        }
        Ok(())
    }
}

impl Copies {
    pub(super) fn load(root: &Path) -> Self {
        let path = root.join("code-drafts.json");
        let copies = read_json(&path, MOST_BYTES).unwrap_or_default();
        let mut result = Self {
            path,
            saver: None,
            copies,
        };
        result.prune(now_ms());
        result
    }

    pub(super) fn prune(&mut self, now: u64) {
        let before = self.copies.len();
        self.copies
            .retain(|copy| copy.closed == 0 || now.saturating_sub(copy.closed) < RETENTION_MS);
        if before != self.copies.len() {
            self.save();
        }
    }

    fn save(&mut self) -> bool {
        if self.copies.len() > super::MOST_DRAFTS {
            return false;
        }
        let Ok(bytes) = serde_json::to_vec(&self.copies) else {
            return false;
        };
        // Leave room for the timestamps when current sessions close.
        if bytes.len() + 20 * self.copies.iter().filter(|copy| copy.closed == 0).count()
            > MOST_BYTES
        {
            return false;
        }
        self.saver
            .get_or_insert_with(|| Saver::file(self.path.clone(), "Code drafts"))
            .save(bytes);
        true
    }

    pub(super) fn follow(&mut self, user: Option<&str>, entries: &[SessionEntry]) {
        let mut changed = false;
        for copy in &mut self.copies {
            let session = &mut copy.owner.session;
            if copy.owner.account.as_deref() == user
                && let Some(entry) = entries.iter().find(|entry| {
                    session.kind == entry.kind
                        && continues(
                            entry,
                            &session.id,
                            session.owner.as_deref(),
                            session.host.as_deref(),
                        )
                })
            {
                session.id.clone_from(&entry.id);
                copy.closed = 0;
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    pub(super) fn close(&mut self, id: &str) {
        let mut changed = false;
        for copy in &mut self.copies {
            if copy.owner.session.id == id && copy.closed == 0 {
                copy.closed = now_ms();
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    pub(super) async fn saved(&self) {
        if let Some(saver) = &self.saver {
            saver.saved().await;
        }
    }
}
