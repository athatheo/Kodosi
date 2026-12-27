//! The sessions that come back after a restart of the host.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::{Here, MAX_JOBS, Runtime, local::Local, restart};
use crate::{
    Command,
    agents::{Agent, AgentLine, Front, only_shows},
    canvas::SavedCanvas,
    network::Earlier,
    saver::{SaveState, Saver, read_json},
    text::Text,
    worktree::Worktree,
};

mod conversation;
mod screens;

pub(super) use conversation::Conversation;
use screens::Screens;
pub(super) use screens::earlier_screen;

const FILE: &str = "terminals.json";
const UPDATING: &str = "updating.json";
const UPDATE_RETURN: Duration = Duration::from_mins(10);
const AGENT_ANSWER: Duration = Duration::from_secs(2);
const MOST_BYTES: usize = super::MAX_SESSIONS * 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Saved {
    pub id: Uuid,
    #[serde(default)]
    pub run: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharing: Option<Sharing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// The conversation that the line brings back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Uuid>,
    #[serde(default)]
    pub on_canvas: SavedCanvas,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Agent>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
    /// Its folder was missing the last time too, and the person has heard of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lacks_folder: bool,
}

impl Saved {
    /// Whether an agent would start in another folder than its own. A drive can still be missing
    /// after a restart.
    fn starts_elsewhere(&self) -> bool {
        self.line.is_some() && nearest_folder(self.folder.as_deref()) != self.folder
    }

    /// This session as it is `now`, with the agent that it had before and that is not up yet.
    fn again(&self, now: Self) -> Self {
        let before = self.clone();
        Self {
            folder: before.folder,
            line: before.line,
            conversation: before.conversation,
            worktree: before.worktree,
            chat: before.chat,
            busy: before.busy,
            lacks_folder: before.lacks_folder,
            ..now
        }
    }

    pub(super) fn earlier(&self) -> Earlier {
        Earlier {
            id: self.id,
            run: self.run,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unfinished {
    Continue,
    Offer,
}

#[derive(Serialize, Deserialize)]
struct Updating {
    at: u64,
    manifest: String,
}

fn fingerprint(sessions: &[Saved]) -> serde_json::Result<String> {
    serde_json::to_vec(sessions).map(|bytes| crate::hex::sha256_hex(&bytes))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Sharing {
    pub owner: String,
    #[serde(rename = "room", default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
}

/// The sessions of the last host, on their way back: read from the file, then waiting for room,
/// then starting. What runs again is saved with them for the next time.
pub(super) struct Restore {
    pub(super) screens: Screens,
    updating: PathBuf,
    updated_at: Option<u64>,
    can_prune: bool,
    /// Nobody has asked for the sessions of the last host yet.
    unasked: bool,
    pending: Vec<Saved>,
    waiting: VecDeque<Saved>,
    starting: BTreeMap<Uuid, Saved>,
    requested: Vec<Saved>,
    save_rejected: bool,
    told_of_folder: bool,
    saver: Saver,
}

fn read_terminals(path: &Path) -> io::Result<Vec<Saved>> {
    read_json(path, MOST_BYTES)
}

impl Restore {
    pub(super) fn load(data_root: &Path) -> Self {
        let file = data_root.join(FILE);
        let (pending, can_prune) = match read_terminals(&file) {
            Ok(saved) => (saved, true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), false),
            Err(error) => {
                tracing::warn!(%error, "could not read the terminals that come back");
                (Vec::new(), false)
            }
        };
        let updating = data_root.join(UPDATING);
        let marker = std::fs::File::open(&updating)
            .ok()
            .and_then(|file| serde_json::from_reader::<_, Updating>(file.take(1024)).ok());
        let consumed = std::fs::remove_file(&updating).is_ok();
        let updated_at = marker
            .filter(|record| {
                consumed && can_prune && fingerprint(&pending).is_ok_and(|id| id == record.manifest)
            })
            .map(|record| record.at);
        Self {
            screens: Screens::new(data_root),
            updating,
            updated_at,
            can_prune,
            requested: pending.clone(),
            // A failed read prevents pruning. Leave that list untouched while
            // idle. Only an unsaved change can hold up an update.
            save_rejected: false,
            told_of_folder: false,
            unasked: !pending.is_empty(),
            pending,
            waiting: VecDeque::new(),
            starting: BTreeMap::new(),
            saver: Saver::file(file, "the terminals that come back"),
        }
    }

    pub(super) fn ready_for_update(&self) -> bool {
        !self.save_rejected && self.saver.state() == SaveState::Saved
    }

    pub(super) async fn finish(&self, update: bool) {
        self.saver.saved().await;
        if !self.save_rejected && self.saver.retry_failed() {
            self.saver.saved().await;
        }
        if !self.ready_for_update() {
            return;
        }
        if self.can_prune {
            let saved = self.requested.iter().map(|terminal| terminal.id);
            self.screens.keep_only(&saved.collect());
        }
        if !update || self.requested.is_empty() {
            return;
        }
        let written = fingerprint(&self.requested)
            .and_then(|manifest| {
                serde_json::to_vec(&Updating {
                    at: crate::clock::now_ms(),
                    manifest,
                })
            })
            .map_err(std::io::Error::other)
            .and_then(|bytes| kodosi_os::fs::write_private(&self.updating, &bytes));
        if let Err(error) = written {
            tracing::warn!(%error, "could not note that the host stops for an update");
        }
    }

    pub(super) fn unfinished(&self, saved: &Saved) -> Option<Unfinished> {
        if !saved.busy {
            return None;
        }
        if only_shows(saved.line.as_deref()?) {
            return None;
        }
        Some(
            if self
                .updated_at
                .is_some_and(|at| came_back(at, crate::clock::now_ms()))
            {
                Unfinished::Continue
            } else {
                Unfinished::Offer
            },
        )
    }

    pub(super) fn take(&mut self) -> Vec<Saved> {
        std::mem::take(&mut self.pending)
    }

    /// Whether sessions of the last host are still to come. Only an app asks for them.
    pub(super) fn is_under_way(&self, app: bool) -> bool {
        app && self.unasked || !self.waiting.is_empty() || !self.starting.is_empty()
    }

    /// Whether this session of the last host is still to come.
    pub(super) fn expects(&self, id: Uuid, app: bool) -> bool {
        let unasked = self.pending.iter().filter(|_| app && self.unasked);
        let coming = unasked.chain(&self.waiting).chain(self.starting.values());
        coming.map(|saved| saved.id).any(|coming| coming == id)
    }

    /// Lets the sessions of the last host wait for their start.
    fn queue(&mut self) {
        self.unasked = false;
        let saved = self.take();
        if !saved.is_empty() {
            tracing::info!(
                terminals = saved.len(),
                "the terminals of the last host come back"
            );
        }
        self.waiting.extend(saved);
    }

    /// The session that comes back next.
    fn next(&mut self) -> Option<Saved> {
        self.waiting.pop_front()
    }

    /// There was no room for it, so it is the next one again.
    fn wait_again(&mut self, saved: Saved) {
        self.waiting.push_front(saved);
    }

    /// It starts as the session with this id.
    fn starts(&mut self, id: Uuid, saved: Saved) {
        self.starting.insert(id, saved);
    }

    /// The session of the last host that comes back as this one, while it starts.
    pub(super) fn brings_back(&self, id: Uuid) -> Option<Earlier> {
        self.starting.get(&id).map(Saved::earlier)
    }

    /// The session runs again. Gives what it was saved with.
    pub(super) fn came_back(&mut self, id: Uuid) -> Option<Saved> {
        self.starting.remove(&id)
    }

    /// The session did not start. It waits for the next time that somebody asks, and the person
    /// hears of it once for all that failed together.
    pub(super) fn failed(&mut self, id: Uuid, error: &crate::Error) -> Option<Text> {
        let saved = self.starting.remove(&id)?;
        tracing::warn!(%error, name = %saved.name, "a terminal did not come back");
        self.pending.push(saved);
        (self.pending.len() == 1)
            .then(|| text!("Kodosi could not reopen every session. Reopen the app to try again."))
    }

    /// The session came back, but its agent waits for its folder. The person hears of it once.
    pub(super) fn lacks_folder(&mut self) -> Option<Text> {
        let told = std::mem::replace(&mut self.told_of_folder, true);
        (!told).then(|| text!("Kodosi did not start every agent, because a folder is missing. Reopen Kodosi when the folder is back, or press Return in the terminal to start the agent anyway."))
    }

    pub(super) fn owner(&self) -> Option<String> {
        self.pending
            .iter()
            .find_map(|terminal| terminal.owner.clone())
    }

    pub(super) async fn keep_returning(&self, data_root: &Path) {
        if !self.can_prune {
            return;
        }
        let sessions = self.pending.iter().map(|terminal| terminal.id).collect();
        crate::canvas::keep_profiles(data_root, &sessions);
        let files = self
            .pending
            .iter()
            .map(|terminal| terminal.files.unwrap_or(terminal.id))
            .collect();
        super::local::keep_files(data_root, files).await;
    }

    pub(super) fn save(&mut self, live: Vec<Saved>) {
        let terminals = self
            .pending
            .iter()
            .chain(&self.waiting)
            .chain(self.starting.values())
            .cloned()
            .chain(live)
            .collect::<Vec<_>>();
        if terminals == self.requested {
            if !self.save_rejected {
                self.saver.retry_failed();
            }
            return;
        }
        self.requested = terminals;
        self.save_rejected = true;
        match serde_json::to_vec(&self.requested) {
            Ok(bytes) if bytes.len() > MOST_BYTES => {
                tracing::warn!(
                    bytes = bytes.len(),
                    "the list of terminals is too large to save"
                );
            }
            Ok(bytes) => {
                self.saver.save(bytes);
                self.save_rejected = false;
            }
            Err(error) => tracing::warn!(%error, "could not save the terminals that come back"),
        }
    }
}

fn came_back(stopped: u64, now: u64) -> bool {
    now.checked_sub(stopped)
        .is_some_and(|age| u128::from(age) <= UPDATE_RETURN.as_millis())
}

pub(super) fn nearest_folder(folder: Option<&str>) -> Option<String> {
    Path::new(folder?)
        .ancestors()
        .find(|folder| folder.is_dir())
        .and_then(Path::to_str)
        .map(str::to_owned)
}

impl Here {
    pub(super) async fn agent_lines(&self) -> HashMap<Uuid, AgentLine> {
        let mut asking = JoinSet::new();
        for (&id, local) in &self.local {
            if local.comes_back()
                && let Some(line) = self.line_of(local)
            {
                asking.spawn(async move { (id, line.await) });
            }
        }
        let mut lines = HashMap::new();
        let answered = tokio::time::timeout(AGENT_ANSWER, async {
            while let Some(answer) = asking.join_next().await {
                if let Ok((id, Some(line))) = answer {
                    lines.insert(id, line);
                }
            }
        })
        .await;
        if answered.is_err() {
            tracing::warn!("an agent conversation was not found before the host stopped");
        }
        lines
    }

    /// The line that starts the agent of a session again, once its terminal tells what runs there.
    fn line_of(&self, local: &Local) -> Option<impl Future<Output = Option<AgentLine>> + use<>> {
        let agent = local.agent()?;
        let launcher = Arc::clone(&self.launcher);
        let terminal = local.terminal.clone();
        let folder = local.record.directory.clone().map(PathBuf::from);
        let changed = local.program.changed.clone();
        Some(async move {
            let shown = terminal.foreground(agent.shown_variable()).await;
            let shown = shown.unwrap_or_default();
            let front = Front {
                arguments: shown.arguments,
                variable: shown.variable,
                group: shown.group,
                folder,
                conversation: terminal.chat.conversation().await,
                silent: terminal.chat.is_silent().await,
                app_conversation: terminal.chat.app_conversation().await,
                changed,
            };
            launcher.line_back(agent, front).await
        })
    }

    pub(super) async fn save_screens(&self) {
        let mut asking = JoinSet::new();
        for (&id, local) in &self.local {
            if local.comes_back() {
                let history = local.terminal.primary_history();
                asking.spawn(async move { (id, history.await) });
            }
        }
        while let Some(answer) = asking.join_next().await {
            if let Ok((id, Ok(screen))) = answer {
                self.restore.screens.keep(id, &screen);
            }
        }
    }
}

impl Runtime {
    pub(super) fn remember_conversations(&mut self) {
        let now = tokio::time::Instant::now();
        let due = self.here.local.iter_mut().filter_map(|(id, local)| {
            let has = local.agent().is_some_and(Agent::comes_back);
            (has && local.comes_back() && local.conversation.ask(now)).then_some(*id)
        });
        for id in due.collect::<Vec<_>>() {
            let local = &self.here.local[&id];
            let program = local.record.program.clone();
            let Some(line) = self.here.line_of(local) else {
                continue;
            };
            self.spawn(line, move |runtime, line, _| {
                if let Some(local) = runtime.here.local.get_mut(&id) {
                    let current = local.record.program == program;
                    local.conversation.found(line.filter(|_| current));
                }
            });
        }
    }

    pub(super) fn save_terminals(&mut self, mut lines: HashMap<Uuid, AgentLine>) {
        let notes = self.here.launcher.notes();
        let now = tokio::time::Instant::now();
        let mut ids = self
            .here
            .local
            .iter()
            .filter(|(_, local)| local.comes_back())
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        let live = ids
            .into_iter()
            .map(|id| {
                let local = &self.here.local[&id];
                let fresh = lines.remove(&id);
                let before = local.conversation.still_returning(fresh.as_ref());
                let agent = local.agent();
                let (line, conversation) = match local.conversation.line_back(fresh, now) {
                    Some(back) => (Some(back.line), back.conversation),
                    None => (agent.and_then(|agent| agent.usual_line_back(&notes)), None),
                };
                let in_chat = local.record.face == Some(crate::agents::SessionFace::Chat);
                let saved = Saved {
                    id,
                    run: local.terminal.incarnation_id,
                    name: local.name.clone(),
                    folder: local.record.directory.clone(),
                    sharing: local.sharing(self.scope.user.as_deref()),
                    owner: self.here.terminals_owner.clone(),
                    chat: agent.filter(|_| in_chat && line.is_some()),
                    line,
                    conversation,
                    worktree: local.branch.as_ref().map(|branch| branch.tree.clone()),
                    files: (local.files.0 != id).then_some(local.files.0),
                    on_canvas: local.terminal.canvas.saved(),
                    busy: agent.is_some()
                        && self.local_entry(id).as_ref().is_some_and(restart::busy),
                    lacks_folder: false,
                };
                match before {
                    Some(before) => before.again(saved),
                    None => saved,
                }
            })
            .collect();
        self.here.restore.save(live);
        if !self.here.restore.ready_for_update() {
            self.postpone_restart();
        }
    }

    pub(super) fn restore_saved(&mut self) {
        self.here.restore.queue();
        self.start_waiting_restores();
    }

    pub(in crate::runtime) fn start_waiting_restores(&mut self) {
        while self.jobs.len() < MAX_JOBS
            && self.here.has_room()
            && let Some(saved) = self.here.restore.next()
        {
            let command = Command::CreateSession {
                request_id: Uuid::now_v7().to_string(),
                name: saved.name.clone(),
                working_dir: nearest_folder(saved.folder.as_deref()),
                project_id: None,
                resume: None,
                branch: None,
                worktrees: None,
                command: saved.line.clone(),
                agent: None,
                prompt: None,
                like: None,
                size: None,
            };
            match self.begin_creation(
                command,
                None,
                super::creation::Restored {
                    files: Some(saved.files.unwrap_or(saved.id)),
                    screen: Some(self.here.restore.screens.file(saved.id)),
                    chat: saved.chat,
                    elsewhere: saved.starts_elsewhere(),
                },
            ) {
                Ok(id) => self.here.restore.starts(id, saved),
                Err(error) => {
                    self.here.restore.wait_again(saved);
                    tracing::debug!(%error, "a terminal waits for room to come back");
                    break;
                }
            }
        }
    }

    pub(super) fn apply_wanted(&mut self) {
        let Some(user) = self.scope.user.clone() else {
            return;
        };
        for (&id, local) in &mut self.here.local {
            if let Some(sharing) = local.wanted.take_if(|sharing| sharing.owner == user) {
                local.access.people = if sharing.project.is_some() {
                    Vec::new()
                } else {
                    sharing.people
                };
                local.set_project(id, sharing.project, &mut self.here.mentions);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy_session() -> Saved {
        serde_json::from_value(serde_json::json!({
            "id": Uuid::now_v7(), "name": "Build", "busy": true, "line": "agent"
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn an_update_only_continues_the_exact_saved_sessions_once() {
        let root = tempfile::tempdir().unwrap();
        let session = Saved {
            line: Some("kodosi acp --resume abc -- tool attach abc".to_owned()),
            ..busy_session()
        };
        let mut host = Restore::load(root.path());
        host.save(vec![session.clone()]);
        host.finish(true).await;
        let mut restored = Restore::load(root.path());
        assert_eq!(restored.unfinished(&session), Some(Unfinished::Continue));
        restored.updated_at = Some(0);
        assert_eq!(restored.unfinished(&session), Some(Unfinished::Offer));
        let attached = Saved {
            line: Some(
                "env 'CLAUDE_CONFIG_DIR=/accounts/work tree' claude attach 90e54ff0".to_owned(),
            ),
            ..session.clone()
        };
        assert_eq!(restored.unfinished(&attached), None);
        let ordinary = Restore::load(root.path());
        assert_eq!(ordinary.unfinished(&session), Some(Unfinished::Offer));

        host.finish(true).await;
        let other = busy_session();
        host.save(vec![other.clone()]);
        host.finish(false).await;
        let replaced = Restore::load(root.path());
        assert_eq!(replaced.unfinished(&other), Some(Unfinished::Offer));
    }

    #[tokio::test]
    async fn a_failed_session_save_defers_updates_and_recovers_without_a_new_edit() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE);
        let mut host = Restore::load(root.path());
        std::fs::create_dir(&path).unwrap();
        let session = busy_session();
        host.save(vec![session.clone()]);
        host.finish(true).await;
        assert!(!host.ready_for_update());
        assert!(!root.path().join(UPDATING).exists());

        std::fs::remove_dir(&path).unwrap();
        host.save(vec![session.clone()]);
        host.finish(false).await;
        assert!(host.ready_for_update());
        assert_eq!(read_terminals(&path).unwrap(), vec![session.clone()]);
        let mut too_big = session.clone();
        too_big.line = Some("x".repeat(MOST_BYTES));
        host.save(vec![too_big]);
        host.finish(true).await;
        assert!(!host.ready_for_update());
        assert_eq!(read_terminals(&path).unwrap(), vec![session]);
        assert!(!root.path().join(UPDATING).exists());

        host.save(Vec::new());
        host.finish(true).await;
        assert!(host.ready_for_update());
        assert!(read_terminals(&path).unwrap().is_empty());
    }
}
