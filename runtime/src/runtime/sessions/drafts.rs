//! The words that a person wrote on this device and did not send. They come back when the app, the
//! computer or the session starts again.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

use super::entry::continues;
use crate::{
    Error, EventBody, Result,
    canvas::Canvas,
    chat::ChatDraft,
    protocol::{ConnectionState, DraftPlace, SessionEntry, SessionKind},
    runtime::Runtime,
    saver::Saver,
    text::Text,
};

mod code;

const MOST_DRAFTS: usize = 32;
/// The letters that one box keeps, as many as a question from a note has.
const MOST_LETTERS: usize = notes::MOST_QUESTION_CHARS;
/// The letters of all boxes together. A letter takes up to six bytes of the file, which can have 1 MiB.
const MOST_LETTERS_IN_ALL: usize = 160_000;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(in crate::runtime) struct Key {
    account: String,
    place: Place,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Place {
    Chat {
        #[serde(flatten)]
        session: Session,
        conversation: String,
    },
    Terminal(Session),
    Marks {
        #[serde(flatten)]
        session: Session,
        key: String,
    },
    Project(String),
    Dosi,
    Launcher,
}

/// The session in which the words stand, and whose computer it runs on.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Session {
    #[serde(rename = "session")]
    id: String,
    kind: SessionKind,
    owner: Option<String>,
    host: Option<String>,
}

impl Key {
    const fn session(&self) -> Option<&Session> {
        match &self.place {
            Place::Chat { session, .. }
            | Place::Terminal(session)
            | Place::Marks { session, .. } => Some(session),
            Place::Project(_) | Place::Dosi | Place::Launcher => None,
        }
    }

    const fn session_mut(&mut self) -> Option<&mut Session> {
        match &mut self.place {
            Place::Chat { session, .. }
            | Place::Terminal(session)
            | Place::Marks { session, .. } => Some(session),
            Place::Project(_) | Place::Dosi | Place::Launcher => None,
        }
    }

    /// The session of these words after its computer started again.
    fn continued<'a>(&self, user: Option<&str>, entry: &'a SessionEntry) -> Option<&'a str> {
        let session = self.session()?;
        let (owner, host) = (session.owner.as_deref(), session.host.as_deref());
        let same = self.account == user.unwrap_or_default()
            && session.kind == entry.kind
            && continues(entry, &session.id, owner, host);
        same.then_some(&entry.id)
    }

    /// The words are about a thing that left the canvas. A canvas that this device does not know now says nothing.
    fn lacks_its_thing(&self, entry: &SessionEntry) -> bool {
        let Place::Marks { session, key } = &self.place else {
            return false;
        };
        let lacks = |canvas: &Canvas| !canvas.holds(key);
        session.id == entry.id && entry.canvas.as_ref().is_some_and(lacks)
    }

    /// A conversation has a name of its own, also in another session. A terminal has none.
    fn has_conversation_of(&self, other: &Self) -> bool {
        let named = |key: &Self| {
            let mut key = key.clone();
            key.session_mut()?.id.clear();
            matches!(key.place, Place::Chat { .. }).then_some(key)
        };
        named(self).is_some_and(|key| Some(key) == named(other))
    }
}

impl Runtime {
    pub(in crate::runtime) fn draft_key(&self, place: &DraftPlace) -> Result<Key> {
        Ok(Key {
            account: self.scope.user.clone().unwrap_or_default(),
            place: match place {
                DraftPlace::Chat {
                    session_id,
                    conversation,
                } => Place::Chat {
                    session: self.drafted_in(session_id)?,
                    conversation: conversation.clone(),
                },
                DraftPlace::Terminal { session_id } => {
                    Place::Terminal(self.drafted_in(session_id)?)
                }
                DraftPlace::Marks { session_id, key } => Place::Marks {
                    session: self.drafted_in(session_id)?,
                    key: key.clone(),
                },
                DraftPlace::Project { project_id } => Place::Project(project_id.clone()),
                DraftPlace::Dosi => Place::Dosi,
                DraftPlace::Launcher => Place::Launcher,
            },
        })
    }

    fn drafted_in(&self, session: &str) -> Result<Session> {
        let writes = |entry: &SessionEntry| {
            entry.id == session
                && entry.connection_state != ConnectionState::Blocked
                && !entry.hidden
        };
        let entry = self
            .session_entries()
            .find(writes)
            .or_else(|| self.dosi_canvases().into_iter().find(writes))
            .ok_or(Error::NotFound)?;
        Self::draft_session(entry)
    }

    fn draft_session(entry: SessionEntry) -> Result<Session> {
        let remote = entry.kind == SessionKind::Remote;
        if remote && (entry.owner_user_id.is_none() || entry.host_device_id.is_none()) {
            return Err(Error::Stale);
        }
        Ok(Session {
            id: entry.id,
            kind: entry.kind,
            owner: entry.owner_user_id.filter(|_| remote),
            host: entry.host_device_id.filter(|_| remote),
        })
    }

    pub(in crate::runtime) fn unsent(&mut self, place: &DraftPlace) -> Result<ChatDraft> {
        let key = self.draft_key(place)?;
        let entries = self.session_entries();
        let listed = entries.map(|entry| entry.id).collect();
        self.drafts.adopt(&key, &listed);
        Ok(self.drafts.get(&key).cloned().unwrap_or_default())
    }

    /// Keeps what a box has now.
    pub(in crate::runtime) fn save_draft(
        &mut self,
        place: &DraftPlace,
        draft: ChatDraft,
    ) -> Result<()> {
        let key = self.draft_key(place)?;
        let unsent = self.drafts.below_leaving(&key, draft);
        self.keep_unsent(key, &unsent);
        Ok(())
    }

    /// Dictation can finish after the editor has moved on. Only the engine still has the latest text and
    /// quote of the old conversation then.
    pub(in crate::runtime) fn append_to_draft(
        &mut self,
        place: &DraftPlace,
        words: &str,
    ) -> Result<()> {
        let key = self.draft_key(place)?;
        let kept = self.drafts.get(&key).cloned().unwrap_or_default();
        self.keep_unsent(key, &kept.append(words));
        Ok(())
    }

    fn keep_unsent(&mut self, key: Key, unsent: &ChatDraft) {
        if let Some(message) = self.drafts.put(key, unsent) {
            self.tell_apps(&EventBody::SessionNotice { message });
        }
    }

    /// The unsent words of the conversation that this chat shows.
    pub(in crate::runtime) fn unsent_message(
        &mut self,
        pipe: Uuid,
        conversation: &str,
    ) -> ChatDraft {
        let session = self.pipes.session(pipe).ok_or(Error::NotFound);
        session
            .and_then(|session| self.unsent(&DraftPlace::chat(session, conversation)))
            .unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    key: Key,
    draft: ChatDraft,
    /// The same words and files that go out again in one turn are the same message. A turn ends
    /// when a message arrived, and when the person empties the draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<Uuid>,
}

impl Saved {
    fn size(&self) -> usize {
        size(&self.draft)
    }

    fn is_empty(&self) -> bool {
        self.size() == 0 && self.turn.is_none()
    }
}

fn size(draft: &ChatDraft) -> usize {
    let quote = draft.quote.as_deref().unwrap_or_default();
    draft.text.chars().count() + quote.chars().count()
}

pub(in crate::runtime) struct Drafts {
    entries: Vec<Saved>,
    code: code::Copies,
    /// The messages that left their box at once and are on their way, by their request. They stay unsent
    /// until they arrived, above what the box has now.
    leaving: BTreeMap<String, (Key, ChatDraft)>,
    /// The box that has more than is kept. Its person knows that.
    full: Option<Key>,
    saver: Saver,
    due: Option<Instant>,
}

impl Drafts {
    pub(in crate::runtime) fn load(root: &Path) -> Self {
        let (entries, saver) = Saver::load(root.join("chat-drafts.json"), "unsent words");
        Self {
            entries,
            code: code::Copies::load(root),
            leaving: BTreeMap::new(),
            full: None,
            saver,
            due: None,
        }
    }

    pub(in crate::runtime) fn get(&self, key: &Key) -> Option<&ChatDraft> {
        self.entries
            .iter()
            .find(|saved| saved.key == *key)
            .map(|saved| &saved.draft)
    }

    fn take(&mut self, key: Key) -> Saved {
        let kept = self.entries.iter().position(|saved| saved.key == key);
        kept.map_or_else(
            || Saved {
                key,
                draft: ChatDraft::default(),
                turn: None,
            },
            |at| self.entries.remove(at),
        )
    }

    /// Keeps the newest ones.
    fn keep(&mut self, saved: Saved) {
        if saved.is_empty() {
            return;
        }
        self.entries.push(saved);
        let mut letters = 0;
        let keep = self
            .entries
            .iter()
            .rev()
            .take(MOST_DRAFTS)
            .take_while(|saved| {
                letters += saved.size();
                letters <= MOST_LETTERS_IN_ALL
            })
            .count();
        self.entries.drain(..self.entries.len() - keep);
    }

    /// All that is unsent there when the box has this now.
    pub(in crate::runtime) fn below_leaving(&self, key: &Key, draft: ChatDraft) -> ChatDraft {
        let left = self.leaving.values().rev();
        left.filter(|(from, _)| from == key)
            .fold(draft, |draft, (_, words)| draft.below(words.clone()))
    }

    /// Keeps all that is unsent there. When that is too much, the last copy stays, and this says so once.
    pub(in crate::runtime) fn put(&mut self, key: Key, draft: &ChatDraft) -> Option<Text> {
        let knows = self.full.take_if(|full| *full == key).is_some();
        if size(draft) > MOST_LETTERS {
            self.full = Some(key);
            return (!knows).then(|| {
                text!("This text is too long to keep for later. Send it now or make it shorter.")
            });
        }
        let before = self.get(&key);
        if before.map_or_else(|| size(draft) == 0, |before| before == draft) {
            return None;
        }
        let mut saved = self.take(key);
        saved.draft = draft.clone();
        if size(draft) == 0 {
            saved.turn = None;
            self.save();
        } else {
            self.due
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(350));
        }
        self.keep(saved);
        None
    }

    /// This message leaves its box at once, because the app shows it as sent.
    pub(in crate::runtime) fn leave(&mut self, request: &str, key: Key, words: ChatDraft) {
        self.leaving.insert(request.to_owned(), (key, words));
    }

    /// The message of a request is on its way no more.
    pub(in crate::runtime) fn left(&mut self, request: &str, arrived: bool) {
        if let Some((key, words)) = self.leaving.remove(request)
            && arrived
        {
            self.arrived(key, &words);
        }
    }

    pub(in crate::runtime) fn turn(&mut self, key: Key) -> Uuid {
        let mut saved = self.take(key);
        let turn = *saved.turn.get_or_insert_with(Uuid::now_v7);
        self.keep(saved);
        self.save();
        turn
    }

    /// A message arrived. What the person wrote since then stays.
    pub(in crate::runtime) fn arrived(&mut self, key: Key, sent: &ChatDraft) {
        let mut saved = self.take(key);
        saved.turn = None;
        saved.draft = saved.draft.without(sent);
        self.keep(saved);
        self.save();
    }

    pub(in crate::runtime) fn follow(&mut self, user: Option<&str>, entries: &[SessionEntry]) {
        self.code.follow(user, entries);
        let before = self.entries.len();
        self.entries
            .retain(|saved| !entries.iter().any(|entry| saved.key.lacks_its_thing(entry)));
        let mut changed = before != self.entries.len();
        for entry in entries.iter().filter(|entry| entry.restored_from.is_some()) {
            for saved in &mut self.entries {
                if let Some(next) = saved.key.continued(user, entry)
                    && let Some(session) = saved.key.session_mut()
                {
                    next.clone_into(&mut session.id);
                    changed = true;
                }
            }
        }
        if changed {
            self.save();
        }
    }

    // A session names only the one before it. A device that was off while the computer restarted
    // twice still knows the conversation, and whose computer it is on.
    fn adopt(&mut self, key: &Key, listed: &BTreeSet<String>) {
        if self.get(key).is_some() {
            return;
        }
        let left = self.entries.iter_mut().rev().find(|saved| {
            let gone = |session: &Session| !listed.contains(&session.id);
            saved.key.has_conversation_of(key) && saved.key.session().is_some_and(gone)
        });
        if let Some(saved) = left {
            saved.key.clone_from(key);
            self.save();
        }
    }

    pub(in crate::runtime) fn forget(&mut self, session: &str) {
        self.code.close(session);
        let before = self.entries.len();
        let of_it = |of: &Session| of.id == session;
        self.entries
            .retain(|saved| !saved.key.session().is_some_and(of_it));
        if before != self.entries.len() {
            self.save();
        }
    }

    fn save(&mut self) {
        self.due = None;
        self.saver.save_json(&self.entries);
    }

    /// When the words that changed are saved.
    pub(in crate::runtime) const fn due(&self) -> Option<Instant> {
        self.due
    }

    pub(in crate::runtime) fn flush(&mut self) {
        if self.due.is_some() {
            self.save();
        }
    }

    pub(in crate::runtime) async fn saved(&mut self) {
        self.flush();
        self.saver.saved().await;
        self.code.saved().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        network::RemoteSession,
        runtime::{
            sessions::remotes::Remote,
            tests::{registry_fixture, remote_session},
        },
    };

    fn list(runtime: &mut Runtime, id: Uuid, before: Option<Uuid>) -> SessionEntry {
        let listed = RemoteSession {
            owner_user_id: "ana".into(),
            host_device_id: "studio".into(),
            restored_from: before,
            ..remote_session(id, Uuid::now_v7())
        };
        let remote = Remote::new(listed, id, None);
        let entry = runtime.remote_entry(&remote);
        runtime.remotes.know(remote);
        entry
    }

    #[tokio::test]
    async fn code_recovery_keeps_the_checkout_token_and_rejects_a_different_viewer_or_run() {
        let (mut runtime, root) = registry_fixture();
        let data = root.path().join("core");
        let before = Uuid::now_v7();
        let old = list(&mut runtime, before, None);
        let draft = crate::protocol::CodeDraft {
            root: "/repo".into(),
            path: "src/lib.rs".into(),
            version: "original".into(),
            text: "new text\n".repeat(25_000),
        };
        runtime
            .keep_code_draft(&old.id, &old.incarnation_id, Some(&draft))
            .unwrap();
        runtime.drafts.saved().await;
        runtime.drafts = Drafts::load(&data);
        assert!(runtime.code_draft(&old.id, "different run").is_err());
        let next = list(&mut runtime, Uuid::now_v7(), Some(before));
        runtime
            .drafts
            .follow(Some("other"), std::slice::from_ref(&next));
        let read = |runtime: &Runtime| runtime.code_draft(&next.id, &next.incarnation_id).unwrap();
        assert_eq!(read(&runtime), None);
        let mut other = next.clone();
        other.host_device_id = Some("other".into());
        runtime.drafts.follow(None, &[other]);
        assert_eq!(read(&runtime), None);
        runtime.drafts.follow(None, std::slice::from_ref(&next));
        assert_eq!(read(&runtime), Some(draft));
        assert!(
            runtime
                .keep_code_draft(&next.id, &old.incarnation_id, None)
                .is_err()
        );
        runtime
            .keep_code_draft(&next.id, &next.incarnation_id, None)
            .unwrap();
        runtime.drafts.saved().await;
        runtime.drafts = Drafts::load(&data);
        assert_eq!(read(&runtime), None);
    }

    #[tokio::test]
    async fn a_closed_code_draft_can_only_be_claimed_once_on_the_same_checkout_and_account() {
        use crate::protocol::{CodeDraft, Reply};
        let (mut runtime, root) = registry_fixture();
        let data = root.path().join("core");
        let before = Uuid::now_v7();
        let first = list(&mut runtime, before, None);
        let other = list(&mut runtime, Uuid::now_v7(), None);
        let draft = CodeDraft {
            root: "/checkout".into(),
            path: "src/lib.rs".into(),
            version: "v1".into(),
            text: String::new(),
        };
        runtime
            .keep_code_draft(&first.id, &first.incarnation_id, Some(&draft))
            .unwrap();
        runtime.drafts.saved().await;
        runtime.drafts = Drafts::load(&data);
        assert_eq!(runtime.sessions_with_code_drafts(), [first.id.clone()]);
        let recover = |rt: &mut Runtime, root: &str, claim: Option<&str>, discard| {
            rt.recover_code_draft(&other.id, &other.incarnation_id, root, claim, discard)
        };
        let empty = |rt: &mut Runtime, root: &str| {
            assert!(matches!(
                recover(rt, root, None, false).unwrap(),
                Reply::CodeRecovery {
                    id: None,
                    path: None,
                    draft: None
                }
            ));
        };
        empty(&mut runtime, &draft.root);
        runtime.drafts.forget(&first.id);
        runtime.remotes.forget(before);
        runtime.drafts.saved().await;
        runtime.drafts = Drafts::load(&data);
        assert!(runtime.sessions_with_code_drafts().is_empty());
        empty(&mut runtime, "/another-checkout");
        runtime.scope.user = Some("another account".into());
        empty(&mut runtime, &draft.root);
        runtime.scope.user = None;
        assert!(
            matches!(recover(&mut runtime, &draft.root, None, false).unwrap(),
            Reply::CodeRecovery { id: Some(id), path: Some(path), draft: None } if id == first.id && path == draft.path)
        );
        assert!(recover(&mut runtime, "/another-checkout", Some(&first.id), true).is_err());
        assert!(
            matches!(recover(&mut runtime, &draft.root, Some(&first.id), false).unwrap(),
            Reply::CodeRecovery { draft: Some(value), .. } if value == draft)
        );
        assert!(recover(&mut runtime, &draft.root, Some(&first.id), true).is_err());
        runtime.drafts.saved().await;
        runtime.drafts = Drafts::load(&data);
        assert_eq!(
            runtime
                .code_draft(&other.id, &other.incarnation_id)
                .unwrap(),
            Some(draft)
        );
    }

    #[tokio::test]
    async fn closing_and_discarding_an_orphan_never_expires_an_active_draft() {
        use crate::protocol::CodeDraft;
        let (mut runtime, root) = registry_fixture();
        let data = root.path().join("core");
        let draft = CodeDraft {
            root: "/checkout".into(),
            path: "main".into(),
            version: "original".into(),
            text: "private".into(),
        };
        let open = |rt: &mut Runtime| {
            let session = list(rt, Uuid::now_v7(), None);
            rt.keep_code_draft(&session.id, &session.incarnation_id, Some(&draft))
                .unwrap();
            session
        };
        let active = open(&mut runtime);
        let discard = open(&mut runtime);
        let next = list(&mut runtime, Uuid::now_v7(), None);
        let remove = |rt: &mut Runtime, id| {
            rt.recover_code_draft(&next.id, &next.incarnation_id, &draft.root, Some(id), true)
        };
        runtime.drafts.forget(&discard.id);
        remove(&mut runtime, &discard.id).unwrap();
        assert!(remove(&mut runtime, &discard.id).is_err());
        let expired = open(&mut runtime);
        runtime.drafts.forget(&expired.id);
        runtime
            .drafts
            .code
            .prune(crate::clock::now_ms() + 30 * 24 * 60 * 60 * 1000);
        runtime.drafts.saved().await;
        runtime.drafts = Drafts::load(&data);
        assert!(remove(&mut runtime, &expired.id).is_err());
        assert_eq!(runtime.sessions_with_code_drafts(), [active.id]);
    }

    #[tokio::test]
    async fn only_the_same_conversation_on_a_verified_restart_recovers_unsent_text() {
        let (mut runtime, root) = registry_fixture();
        let data = root.path().join("core");
        let id = Uuid::now_v7();
        let next = Uuid::now_v7();
        list(&mut runtime, id, None);
        let key = |runtime: &Runtime, session: Uuid, conversation: &str| {
            let place = DraftPlace::chat(session, conversation);
            runtime.draft_key(&place).unwrap()
        };
        let mut draft = ChatDraft {
            text: "/review\n  keep this\n".into(),
            literal: true,
            quote: None,
        };
        let before = key(&runtime, id, "one");
        runtime.drafts.put(before.clone(), &draft);
        let turn = runtime.drafts.turn(before);
        runtime.drafts.saved().await;
        let mut again = Drafts::load(&data);
        let mut restart = list(&mut runtime, next, Some(id));
        let one = key(&runtime, next, "one");
        again.follow(Some("other"), std::slice::from_ref(&restart));
        restart.host_device_id = Some("elsewhere".into());
        again.follow(None, std::slice::from_ref(&restart));
        restart.host_device_id = Some("studio".into());
        restart.owner_user_id = Some("other".into());
        again.follow(None, std::slice::from_ref(&restart));
        assert!(again.get(&one).is_none());
        restart.owner_user_id = Some("ana".into());
        again.follow(None, &[restart]);
        assert_eq!(again.get(&one), Some(&draft));
        assert!(again.get(&key(&runtime, next, "two")).is_none());
        assert_eq!(again.turn(one.clone()), turn, "sent before the restart");

        let oversize = ChatDraft {
            text: "x".repeat(MOST_LETTERS - 1),
            quote: Some("ab".into()),
            literal: false,
        };
        again.put(one.clone(), &oversize);
        again.saved().await;
        assert_eq!(Drafts::load(&data).get(&one), Some(&draft));

        let sent = draft.clone();
        draft.text.push_str("edited later");
        again.put(one.clone(), &draft);
        again.arrived(one.clone(), &sent);
        assert_eq!(again.get(&one).unwrap().text, "edited later");
        assert_ne!(again.turn(one.clone()), turn, "the next message");
        again.put(one, &ChatDraft::default());
        again.saved().await;
        assert!(Drafts::load(&data).entries.is_empty());
    }

    #[tokio::test]
    async fn unsent_text_finds_its_conversation_after_restarts_that_this_device_missed() {
        let (mut runtime, _root) = registry_fixture();
        let [old, now] = [Uuid::now_v7(), Uuid::now_v7()];
        let draft = ChatDraft {
            text: "keep this".into(),
            literal: false,
            quote: None,
        };
        list(&mut runtime, old, None);
        let key = runtime.draft_key(&DraftPlace::chat(old, "one")).unwrap();
        runtime.drafts.put(key, &draft);
        list(&mut runtime, now, Some(Uuid::now_v7()));
        let unsent = |runtime: &mut Runtime, host: &str, conversation: &str| {
            let remote = runtime.remotes.get_mut(now).unwrap();
            remote.listed.host_device_id = host.into();
            runtime
                .unsent(&DraftPlace::chat(now, conversation))
                .unwrap()
        };
        let none = ChatDraft::default();
        let there = unsent(&mut runtime, "studio", "one");
        assert_eq!(there, none, "its session is there");
        runtime.remotes.forget(old);
        assert_eq!(unsent(&mut runtime, "elsewhere", "one"), none);
        assert_eq!(unsent(&mut runtime, "studio", "two"), none);
        assert_eq!(unsent(&mut runtime, "studio", "one"), draft);
    }

    #[tokio::test]
    async fn words_under_a_terminal_follow_its_session_and_go_to_no_other() {
        let (mut runtime, root) = registry_fixture();
        let [id, other, next] = [Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()];
        let place = |session: Uuid| DraftPlace::Terminal {
            session_id: session.to_string(),
        };
        let draft = ChatDraft {
            text: "a long answer".into(),
            literal: false,
            quote: None,
        };
        list(&mut runtime, id, None);
        let key = runtime.draft_key(&place(id)).unwrap();
        runtime.drafts.put(key, &draft);
        runtime.drafts.saved().await;
        runtime.drafts = Drafts::load(&root.path().join("core"));
        list(&mut runtime, other, None);
        runtime.remotes.forget(id);
        let none = ChatDraft::default();
        assert_eq!(runtime.unsent(&place(other)).unwrap(), none);
        let restart = list(&mut runtime, next, Some(id));
        runtime.drafts.follow(None, &[restart]);
        assert_eq!(runtime.unsent(&place(next)).unwrap(), draft);
        runtime.drafts.forget(&next.to_string());
        assert_eq!(runtime.unsent(&place(next)).unwrap(), none);
    }

    #[tokio::test]
    async fn words_about_a_thing_on_the_canvas_go_with_it_and_stay_while_nobody_knows_the_canvas() {
        let (mut runtime, _root) = registry_fixture();
        let id = Uuid::now_v7();
        let mut entry = list(&mut runtime, id, None);
        let marks = DraftPlace::Marks {
            session_id: id.to_string(),
            key: "browser".into(),
        };
        let key = runtime.draft_key(&marks).unwrap();
        runtime.drafts.put(key, &"Why is this red?".into());
        entry.canvas = None;
        runtime.drafts.follow(None, std::slice::from_ref(&entry));
        assert_eq!(runtime.unsent(&marks).unwrap().text, "Why is this red?");
        entry.canvas = Some(Canvas::default());
        runtime.drafts.follow(None, &[entry]);
        assert_eq!(runtime.unsent(&marks).unwrap(), ChatDraft::default());
    }
}
