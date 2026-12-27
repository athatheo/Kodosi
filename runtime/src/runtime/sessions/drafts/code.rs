//! Unsaved source stays on the viewing device. It never travels through the
//! session's shared canvas, agent commands or repository worker.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{ConnectionState, Error, Result, Runtime, Saver, Session, SessionEntry};
use crate::{protocol::CodeDraft, saver::read_json};

// A source file may itself fill the entire chat draft budget. Keep a separate
// file and never evict a different session to make room.
const MOST_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Owner {
    account: Option<String>,
    session: Session,
}

#[derive(Serialize, Deserialize)]
struct Copy {
    owner: Owner,
    draft: CodeDraft,
}

pub(super) struct Copies {
    path: PathBuf,
    loaded: bool,
    saver: Option<Saver>,
    copies: Vec<Copy>,
}

impl Runtime {
    fn code_owner(&self, id: &str, run: Option<&str>) -> Result<Owner> {
        let entry = self
            .entry(crate::ids::parse_id(id)?)
            .filter(|entry| {
                run.is_none_or(|run| entry.incarnation_id == run)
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

    /// One private list for this desktop. No draft paths or text are advertised.
    pub(in crate::runtime) fn sessions_with_code_drafts(&mut self) -> Vec<String> {
        self.drafts.code.open();
        self.drafts
            .code
            .copies
            .iter()
            .filter(|copy| copy.owner.account == self.scope.user)
            .filter_map(|copy| {
                let id = &copy.owner.session.id;
                (self.code_owner(id, None).ok()? == copy.owner).then(|| id.clone())
            })
            .collect()
    }

    pub(in crate::runtime) fn code_draft(
        &mut self,
        id: &str,
        run: &str,
    ) -> Result<Option<CodeDraft>> {
        let owner = self.code_owner(id, Some(run))?;
        self.drafts.code.open();
        let store = &self.drafts.code;
        Ok(store.active(&owner).map(|i| store.copies[i].draft.clone()))
    }

    /// Code is off on this desktop: nothing of it stays, in memory or on disk.
    #[cfg(feature = "host")]
    pub(in crate::runtime) fn drop_code_drafts(&mut self) {
        let store = &mut self.drafts.code;
        // An unread file is emptied without loading up to 16 MiB of source first.
        let unread =
            !store.loaded && std::fs::metadata(&store.path).is_ok_and(|file| file.len() > 2);
        let held = !store.copies.is_empty();
        store.copies = Vec::new();
        store.loaded = true;
        if unread || held {
            store.save();
        }
    }

    pub(in crate::runtime) fn keep_code_draft(
        &mut self,
        id: &str,
        run: &str,
        draft: Option<&CodeDraft>,
    ) -> Result<()> {
        let owner = self.code_owner(id, Some(run))?;
        let store = &mut self.drafts.code;
        store.open();
        let old = store.active(&owner);
        if old.map(|i| &store.copies[i].draft) == draft {
            return Ok(());
        }
        let before = old.map(|i| store.copies.swap_remove(i));
        if let Some(draft) = draft {
            store.copies.push(Copy {
                owner,
                draft: draft.clone(),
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
    pub(super) fn new(root: &Path) -> Self {
        Self {
            path: root.join("code-drafts.json"),
            loaded: false,
            saver: None,
            copies: Vec::new(),
        }
    }

    /// An idle app need not read up to 16 MiB of source on startup. A verified
    /// session transfer or close must still update its copy before first use.
    fn open(&mut self) {
        if !self.loaded {
            self.copies = read_json(&self.path, MOST_BYTES).unwrap_or_default();
            self.loaded = true;
        }
    }

    fn active(&self, owner: &Owner) -> Option<usize> {
        self.copies.iter().position(|copy| copy.owner == *owner)
    }

    pub(super) fn save(&mut self) -> bool {
        if self.copies.len() > super::MOST_DRAFTS {
            return false;
        }
        let Ok(bytes) = serde_json::to_vec(&self.copies) else {
            return false;
        };
        if bytes.len() > MOST_BYTES {
            return false;
        }
        self.saver
            .get_or_insert_with(|| Saver::file(self.path.clone(), "Code drafts"))
            .save(bytes);
        true
    }

    pub(super) fn transfer(&mut self, user: Option<&str>, entry: &SessionEntry) -> bool {
        self.open();
        let Some(copy) = self.copies.iter_mut().find(|copy| {
            copy.owner.account.as_deref() == user && copy.owner.session.continues_as(entry)
        }) else {
            return false;
        };
        copy.owner.session.id.clone_from(&entry.id);
        true
    }

    /// Only the definitive session-end path calls this. A missing catalog
    /// entry can also mean the viewer is offline or temporarily signed out.
    pub(super) fn forget(&mut self, id: &str) {
        self.open();
        let before = self.copies.len();
        self.copies.retain(|copy| copy.owner.session.id != id);
        if self.copies.len() != before {
            self.save();
        }
    }

    pub(super) async fn saved(&self) {
        if let Some(saver) = &self.saver {
            saver.saved().await;
        }
    }
}
