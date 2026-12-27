//! Unsaved source stays on the viewing device. It never travels through the
//! session's shared canvas, agent commands or repository worker.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{ConnectionState, Error, Result, Runtime, Saver, Session, SessionEntry, continues};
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
    saver: Option<Saver>,
    copies: Vec<Copy>,
}

impl Runtime {
    fn code_owner(&self, id: &str, run: &str) -> Result<Owner> {
        let entry = self
            .session_entries()
            .find(|entry| {
                entry.id == id
                    && entry.incarnation_id == run
                    && !entry.hidden
                    && entry.connection_state != ConnectionState::Blocked
            })
            .ok_or(Error::Stale)?;
        Ok(Owner {
            account: self.scope.user.clone(),
            session: Self::draft_session(entry)?,
        })
    }

    pub(in crate::runtime) fn code_draft(&self, id: &str, run: &str) -> Result<Option<CodeDraft>> {
        let owner = self.code_owner(id, run)?;
        Ok(self
            .drafts
            .code
            .copies
            .iter()
            .find(|item| item.owner == owner)
            .map(|item| item.draft.clone()))
    }

    pub(in crate::runtime) fn keep_code_draft(
        &mut self,
        id: &str,
        run: &str,
        draft: Option<&CodeDraft>,
    ) -> Result<()> {
        let owner = self.code_owner(id, run)?;
        let store = &mut self.drafts.code;
        let old = store.copies.iter().position(|item| item.owner == owner);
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
    pub(super) fn load(root: &Path) -> Self {
        let path = root.join("code-drafts.json");
        let copies = read_json(&path, MOST_BYTES).unwrap_or_default();
        Self {
            path,
            saver: None,
            copies,
        }
    }

    fn save(&mut self) -> bool {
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
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    pub(super) fn forget(&mut self, id: &str) {
        let before = self.copies.len();
        self.copies.retain(|copy| copy.owner.session.id != id);
        if before != self.copies.len() {
            self.save();
        }
    }

    pub(super) async fn saved(&self) {
        if let Some(saver) = &self.saver {
            saver.saved().await;
        }
    }
}
