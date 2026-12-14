use std::{
    collections::VecDeque,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    AGENTS, DosiAgent, DosiBody, DosiComputer, DosiFound, DosiInstructions, DosiItem, DosiListen,
    DosiLive, DosiLiveItem, DosiPage, DosiQueued, DosiRecord, DosiSnapshot, DosiState, DosiTone,
    DosiToolStatus, Ended, ListenSide, ListenWord, Listening, MAX_INSTRUCTIONS_BYTES,
    MAX_MEMORY_BYTES, MAX_MEMORY_LINES, SharedInstructions, SharedMemory, TOKEN_VARIABLE,
    adapters::{Adapter, Choice, Event},
    chat::{Account, Chat, Heard, Message, Output},
    check_memory, context, conversation, folder, live, memory_lines,
    process::{self, Child, Spawn},
    store::{ProviderConversation, Saved, Store, TurnTime},
};
use crate::{
    Error, Result,
    agents::{self, Agent, AgentChoice, AgentChoiceChange, Launcher},
};

const IDLE_LIFE: Duration = Duration::from_mins(10);
const SETUP_WAIT: Duration = Duration::from_secs(30);
const STOP_GRACE: Duration = Duration::from_secs(6);
const FLUSH_DELAY: Duration = Duration::from_millis(80);
const BEAT: Duration = Duration::from_mins(3);
const MAX_QUEUED: usize = super::chat::MAX_WAITING;
const MAX_CONVERSATIONS: usize = 8;
const SPOKEN_EFFORT: &str = "low";
const SPOKEN: &str = "(The user spoke to you, and a TTS model will speak your reply aloud. That \
    voice is your voice. Write the way people actually talk, not the way people write.\n\n\
    Spoken and written language are different: the user is listening once, often without looking \
    at a screen. Use natural conversational phrasing, contractions, and rhythm that sounds good \
    aloud. Avoid markdown, bullet lists, headings, code blocks, raw file paths, URLs, and symbols \
    that sound awkward when spoken. Explain what happened in plain speech instead of reciting raw \
    output, and keep it easy to follow by ear.\n\n\
    Speech recognition can mishear names or pick up the tail of your last reply from the mic; act \
    on the likely meaning without pointing out transcription errors. Anything you put in a code \
    block, table, or on your canvas isn't spoken, so give the answer aloud first and mention it's \
    there if they want to look. If a request needs deep work or longer reasoning, offer to hand \
    it off to a session or follow up in text.)";

pub(crate) enum Run {
    Prepared {
        process: u64,
        result: std::result::Result<agents::Runner, String>,
    },
    Line {
        process: u64,
        line: String,
    },
    Exited {
        process: u64,
        error: Option<String>,
    },
    SetupExpired {
        process: u64,
    },
    Idle {
        process: u64,
        turns: u64,
    },
    Late {
        process: u64,
        turns: u64,
    },
    Flush,
    Agents(Vec<DosiAgent>),
    Beat {
        generation: u64,
        turns: u64,
    },
}

pub(crate) struct Typing {
    pub session: String,
    pub text: String,
}

pub(crate) type Answer<T> = futures_util::future::BoxFuture<'static, T>;

pub(crate) trait Runners: Send + Sync {
    fn installed(&self) -> Answer<Option<Vec<DosiAgent>>>;
    fn runner(
        &self,
        agent: Agent,
        account: Option<String>,
    ) -> Answer<std::result::Result<agents::Runner, String>>;
}

pub(crate) struct Installed {
    pub launcher: Arc<Launcher>,
    pub shell: PathBuf,
    pub home: PathBuf,
}

impl Runners for Installed {
    fn installed(&self) -> Answer<Option<Vec<DosiAgent>>> {
        let launcher = Arc::clone(&self.launcher);
        Box::pin(async move {
            let catalog = launcher.catalog().await.ok()?;
            Some(installed(&catalog))
        })
    }

    fn runner(
        &self,
        agent: Agent,
        account: Option<String>,
    ) -> Answer<std::result::Result<agents::Runner, String>> {
        let launcher = Arc::clone(&self.launcher);
        let (shell, home) = (self.shell.clone(), self.home.clone());
        Box::pin(async move { prepare(&launcher, &shell, &home, agent, account.as_deref()).await })
    }
}

fn installed(catalog: &agents::AgentCatalog) -> Vec<DosiAgent> {
    AGENTS
        .into_iter()
        .map(|agent| DosiAgent {
            agent,
            installed: catalog
                .agents
                .iter()
                .any(|info| info.agent == agent && info.installed),
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Working,
    Stopping,
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    conversation: String,
    agent: Agent,
    account: String,
    effort: Option<String>,
}

impl Key {
    fn matches(&self, saved: &ProviderConversation) -> bool {
        saved.conversation == self.conversation
            && saved.agent == self.agent
            && saved.account == self.account
    }
}

struct Running {
    child: Child,
    adapter: Adapter,
    key: Key,
    text: String,
    resuming: bool,
}

pub(crate) struct Engine {
    runners: Arc<dyn Runners>,
    chat: Chat,
    store: Store,
    folder: PathBuf,
    saved: Saved,
    agents: Vec<DosiAgent>,
    phase: Phase,
    turns: u64,
    queue: VecDeque<(DosiQueued, Option<String>)>,
    process: Option<Running>,
    preparing: Option<(u64, Key, Option<String>, String)>,
    processes: u64,
    notes: Vec<String>,
    wake: bool,
    token: String,
    edited: bool,
    memory_edited: bool,
    oversized_soul: bool,
    oversized_memory: bool,
    skills_text: Option<String>,
    restart: bool,
    turn_ran_tool: bool,
    dirty: Vec<String>,
    told: live::Book,
    listening: Option<Listening>,
    migrating_memory: Option<String>,
}

impl Engine {
    pub(crate) fn load(
        data_root: &Path,
        home: &Path,
        runners: Arc<dyn Runners>,
    ) -> (Self, mpsc::Receiver<Message>) {
        let (chat, receiver) = Chat::load(data_root);
        let store = Store::open(data_root);
        let engine = Self {
            runners,
            folder: folder::path(home),
            saved: store.load(),
            agents: Vec::new(),
            phase: Phase::Idle,
            turns: 0,
            queue: VecDeque::new(),
            process: None,
            preparing: None,
            processes: 0,
            notes: Vec::new(),
            wake: false,
            token: Uuid::now_v7().to_string(),
            edited: store.instructions().is_some(),
            memory_edited: store.memory(chat.book()).is_some(),
            oversized_soul: false,
            oversized_memory: false,
            skills_text: None,
            restart: false,
            turn_ran_tool: false,
            dirty: Vec::new(),
            told: live::Book::default(),
            listening: None,
            migrating_memory: None,
            chat,
            store,
        };
        (engine, receiver)
    }

    pub(crate) fn sender(&self) -> mpsc::Sender<Message> {
        self.chat.sender()
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.chat.generation()
    }

    pub(crate) fn share(
        &mut self,
        account: Option<(Uuid, String)>,
        computer: impl FnOnce() -> String,
        out: &mut Output,
    ) {
        let account = account.map(|(user, device)| Account {
            user,
            device,
            computer: String::new(),
        });
        if !self.chat.differs(account.as_ref()) {
            return;
        }
        self.hang_up(false, out);
        self.quiet();
        let joining = matches!(self.chat.book(), super::store::Book::Local) && account.is_some();
        let local_memory = if joining {
            if self.folder.exists() {
                self.sync_local_files(out);
            }
            self.store.memory(super::store::Book::Local)
        } else {
            None
        };
        let account = account.map(|account| Account {
            computer: computer(),
            ..account
        });
        self.chat.share(account, out);
        if self.agents.is_empty() {
            self.refresh_agents();
        }
        self.migrating_memory = local_memory;
        self.memory_edited = self.store.memory(self.chat.book()).is_some();
        if self.folder.exists() {
            if let Err(error) = self.prepare_folder() {
                tracing::warn!(%error, "Dosi's folder did not update for the account");
            }
        } else if self.saved.mirrored_memory.is_some() {
            self.saved.mirrored_memory = None;
            self.save();
        }
    }

    fn quiet(&mut self) {
        self.end_process();
        self.phase = Phase::Idle;
        self.preparing = None;
        self.queue.clear();
        self.notes.clear();
        self.wake = false;
        self.dirty.clear();
        self.oversized_soul = false;
        self.oversized_memory = false;
        self.skills_text = None;
        self.restart = false;
        self.turn_ran_tool = false;
    }

    pub(crate) fn learn(&mut self, catalog: &agents::AgentCatalog, out: &mut Output) {
        let agents = installed(catalog);
        if agents != self.agents {
            self.agents = agents;
            out.snapshot = true;
        }
    }

    fn refresh_agents(&self) {
        let installed = self.runners.installed();
        let messages = self.chat.sender();
        tokio::spawn(async move {
            if let Some(agents) = installed.await {
                drop(messages.send(Message::Run(Run::Agents(agents))).await);
            }
        });
    }

    fn later(&self, delay: Duration, run: Run) {
        self.chat.later(delay, Message::Run(run));
    }

    fn agent(&self) -> Option<Agent> {
        let installed = |agent: Agent| {
            self.agents.is_empty()
                || self
                    .agents
                    .iter()
                    .any(|known| known.agent == agent && known.installed)
        };
        self.saved
            .setup
            .agent
            .filter(|agent| installed(*agent))
            .or_else(|| AGENTS.into_iter().find(|agent| installed(*agent)))
    }

    fn account(&self, agent: Agent) -> String {
        self.saved
            .setup
            .pick(agent)
            .account
            .unwrap_or_else(|| "default".to_owned())
    }

    fn free(&self) -> bool {
        self.phase == Phase::Idle && self.chat.remote().is_none() && self.chat.ready()
    }

    pub(crate) fn snapshot(&self) -> Value {
        let state = match (self.phase, self.chat.remote()) {
            _ if !self.saved.on => DosiState::Off,
            (Phase::Stopping, _) => DosiState::Stopping,
            (Phase::Idle, Some(remote)) if remote.stopping() => DosiState::Stopping,
            (Phase::Working, _) | (Phase::Idle, Some(_)) => DosiState::Working,
            (Phase::Idle, None) if self.agent().is_none() => DosiState::Unavailable,
            (Phase::Idle, None) if !self.chat.ready() => DosiState::Connecting,
            (Phase::Idle, None) => DosiState::Idle,
        };
        let (conversation, items, earlier) = self.chat.conversation_snapshot();
        let snapshot = DosiSnapshot {
            state,
            working_here: self.works(),
            setup: AgentChoice {
                agent: self.agent(),
                picks: AGENTS.map(|agent| self.saved.setup.pick(agent)).to_vec(),
                view_chosen: false,
            },
            agents: self.agents.clone(),
            instructions_edited: self.edited,
            memory_edited: self.memory_edited,
            folder: self.folder.to_string_lossy().into_owned(),
            shared: self.chat.shared(),
            sync_problem: self.chat.sync_problem(),
            remote: self.chat.remote_snapshot(),
            conversation,
            items,
            earlier,
            queued: self
                .queue
                .iter()
                .map(|(message, _)| message.clone())
                .collect(),
            asks: self.chat.waiting(),
            last: self.chat.last(),
            listen: self.listening.as_ref().map(Listening::state),
        };
        json!({"type":"dosi.snapshot","dosi":snapshot})
    }

    fn unfinished(&self) -> Option<(&str, Vec<&DosiItem>)> {
        self.chat
            .conversation()
            .filter(|_| self.phase != Phase::Idle)?
            .unfinished()
    }

    pub(crate) fn live_version(&self) -> u64 {
        self.unfinished()
            .map_or(0, |(turn, items)| live::version(turn, &items))
    }

    pub(crate) fn live_since(&mut self, after: Option<u64>) -> (u64, Option<DosiLive>) {
        let Some((turn, items)) = self.unfinished() else {
            return (0, None);
        };
        let version = live::version(turn, &items);
        if after == Some(version) {
            return (version, None);
        }
        let live = DosiLive {
            turn: turn.to_owned(),
            items: items
                .into_iter()
                .map(|item| DosiLiveItem {
                    item: item.clone(),
                    from: None,
                })
                .collect(),
        };
        self.told.note(version, &live);
        (version, Some(self.told.since(after, live)))
    }

    pub(crate) fn watched(&self) -> Option<(String, String)> {
        self.chat.watched()
    }

    #[cfg(feature = "talk")]
    pub(crate) fn conversation(&self) -> Option<String> {
        self.chat.conversation().map(|open| open.id.clone())
    }

    #[cfg(feature = "talk")]
    pub(crate) fn works_on(&self, turn: &str) -> bool {
        let here = self.phase != Phase::Idle
            && self
                .chat
                .conversation()
                .is_some_and(|conversation| conversation.turn() == Some(turn));
        here || self.chat.works_on(turn)
    }

    #[cfg(feature = "talk")]
    pub(crate) fn awaits(&self, turn: &str) -> bool {
        self.works_on(turn) || self.chat.awaits(turn)
    }

    #[cfg(feature = "talk")]
    pub(crate) fn take_back_turn(
        &mut self,
        turn: &str,
        out: &mut Output,
    ) -> Result<Option<String>> {
        self.chat.take_back_turn(turn, out)
    }

    pub(crate) fn live(&mut self, live: DosiLive, out: &mut Output) -> bool {
        self.chat.live(live, out)
    }

    fn save(&self) {
        self.store.save(&self.saved);
    }

    pub(crate) const fn is_on(&self) -> bool {
        self.saved.on
    }

    /// A call that Dosi listens to is work too, so that the computer neither sleeps nor restarts
    /// for an update during it.
    pub(crate) fn works(&self) -> bool {
        self.phase != Phase::Idle || self.listening.is_some()
    }

    pub(crate) fn folder(&mut self) -> std::io::Result<PathBuf> {
        self.prepare_folder()?;
        Ok(self.folder.clone())
    }

    fn prepare_folder(&mut self) -> std::io::Result<()> {
        let soul = mirrored_text(&self.instructions());
        let memory = mirrored_text(&self.memory_text());
        let write_soul = (!self.oversized_soul).then_some(soul.as_str());
        let write_memory = (!self.oversized_memory).then_some(memory.as_str());
        folder::prepare(&self.folder, write_soul, write_memory)?;
        self.skills_text = Some(folder::skills(&self.folder));
        let mut changed = false;
        if let Some(soul) = write_soul {
            let soul_hash = crate::hex::sha256_hex(soul.as_bytes());
            if self.saved.mirrored_soul.as_deref() != Some(soul_hash.as_str()) {
                self.saved.mirrored_soul = Some(soul_hash);
                changed = true;
            }
        }
        if let Some(memory) = write_memory {
            let memory_hash = crate::hex::sha256_hex(memory.as_bytes());
            if self.saved.mirrored_memory.as_deref() != Some(memory_hash.as_str()) {
                self.saved.mirrored_memory = Some(memory_hash);
                changed = true;
            }
        }
        if changed {
            self.save();
        }
        Ok(())
    }

    fn instructions(&self) -> String {
        self.store
            .instructions()
            .unwrap_or_else(|| folder::DEFAULT_SOUL.to_owned())
    }

    fn memory_text(&self) -> String {
        self.store
            .memory(self.chat.book())
            .unwrap_or_else(|| folder::DEFAULT_MEMORY.to_owned())
    }

    /// Picks up direct local edits to `SOUL.md`, `MEMORY.md`, or `skills/` in `~/.kodosi/dosi/`.
    fn sync_local_files(&mut self, out: &mut Output) {
        self.sync_files(false, out);
    }

    fn sync_files(&mut self, after_turn: bool, out: &mut Output) {
        match read_edited_file(
            &self.folder.join(folder::SOUL_FILE),
            self.saved.mirrored_soul.as_deref(),
            self.store.instructions().is_none(),
            MAX_INSTRUCTIONS_BYTES,
            None,
        ) {
            LocalFileEdit::Changed(text, hash) => {
                self.oversized_soul = false;
                let normalized = normalized_soul(Some(&text));
                if self.store.instructions().as_deref() != normalized.as_deref() {
                    if let Err(error) = self.store.set_instructions(normalized.as_deref()) {
                        tracing::warn!(%error, "local SOUL.md edit was not saved");
                    } else {
                        self.edited = normalized.is_some();
                        self.saved.mirrored_soul = Some(hash);
                        self.save();
                        self.restart_process();
                        out.snapshot = true;
                        out.save = self.chat.save(SharedInstructions { text: normalized });
                    }
                } else {
                    self.saved.mirrored_soul = Some(hash);
                    self.save();
                }
            }
            LocalFileEdit::Unchanged => {
                self.oversized_soul = false;
            }
            LocalFileEdit::TooLarge => {
                self.note_unusable_local_file(folder::SOUL_FILE, true);
            }
            LocalFileEdit::Invalid => {
                self.note_unusable_local_file(folder::SOUL_FILE, false);
            }
        }
        match read_edited_file(
            &self.folder.join(folder::MEMORY_FILE),
            self.saved.mirrored_memory.as_deref(),
            self.store.memory(self.chat.book()).is_none(),
            MAX_MEMORY_BYTES,
            Some(MAX_MEMORY_LINES),
        ) {
            LocalFileEdit::Changed(text, hash) => {
                self.oversized_memory = false;
                let normalized = normalized_memory(Some(&text));
                if self.store.memory(self.chat.book()).as_deref() != normalized.as_deref() {
                    if let Err(error) = self
                        .store
                        .set_memory(self.chat.book(), normalized.as_deref())
                    {
                        tracing::warn!(%error, "local MEMORY.md edit was not saved");
                    } else {
                        self.memory_edited = normalized.is_some();
                        self.saved.mirrored_memory = Some(hash);
                        self.save();
                        // What Dosi wrote to its memory during a tool-using turn is in its conversation already;
                        // external edits (outside a turn or during a pure-text turn) require restarting the agent.
                        if !after_turn || !self.turn_ran_tool {
                            self.restart_process();
                        }
                        out.snapshot = true;
                        out.save_memory = self.chat.save_memory(SharedMemory { text: normalized });
                    }
                } else {
                    self.saved.mirrored_memory = Some(hash);
                    self.save();
                }
            }
            LocalFileEdit::Unchanged => {
                self.oversized_memory = false;
            }
            LocalFileEdit::TooLarge => {
                self.note_unusable_local_file(folder::MEMORY_FILE, true);
            }
            LocalFileEdit::Invalid => {
                self.note_unusable_local_file(folder::MEMORY_FILE, false);
            }
        }
        if let Some(known) = &self.skills_text {
            let skills = folder::skills(&self.folder);
            if skills != *known {
                self.skills_text = Some(skills);
                self.restart_process();
            }
        }
    }

    fn note_unusable_local_file(&mut self, file: &str, too_large: bool) {
        let is_memory = file == folder::MEMORY_FILE;
        let flag = if is_memory {
            &mut self.oversized_memory
        } else {
            &mut self.oversized_soul
        };
        let kib = if is_memory {
            MAX_MEMORY_BYTES / 1024
        } else {
            MAX_INSTRUCTIONS_BYTES / 1024
        };
        if too_large {
            tracing::warn!(
                file,
                kib,
                "local profile file exceeds sync limit and was not synced"
            );
        } else {
            tracing::warn!(
                file,
                "local profile file is not valid UTF-8 text and was not synced"
            );
        }
        if !*flag {
            *flag = true;
            let notice = match (too_large, is_memory) {
                (true, true) => format!(
                    "(Kodosi note: `{file}` exceeds the {MAX_MEMORY_LINES}-line / {kib} KiB limit, so your local edit was kept on disk but not synced or loaded into your instructions. Trim `{file}`—move longer notes into `notes/` with one-line pointers—to sync it.)"
                ),
                (true, false) => format!(
                    "(Kodosi note: `{file}` exceeds the {kib} KiB sync limit, so your local edit was kept on disk but not synced or loaded into your instructions. Trim `{file}` below {kib} KiB to sync it.)"
                ),
                (false, _) => format!(
                    "(Kodosi note: `{file}` is not valid UTF-8 text, so your local edit was kept on disk but not synced or loaded into your instructions.)"
                ),
            };
            self.notes.push(notice);
        }
    }

    pub(crate) fn send(
        &mut self,
        text: &str,
        attachments: Vec<super::DosiAttachment>,
        context: Option<String>,
        computer: Option<DosiComputer>,
        spoken: bool,
        out: &mut Output,
    ) -> Result<()> {
        let text = text.trim();
        if let Some(computer) = computer.filter(|computer| computer.device != self.chat.device()) {
            return self
                .chat
                .ask(text, attachments, context, computer, spoken, out);
        }
        if !self.saved.on {
            return Err(Error::Refused(text!(
                "Dosi is off on this computer. Turn it on in Settings."
            )));
        }
        if self.agent().is_none() {
            return Err(Error::Refused(text!(
                "Install Claude Code, Codex, or Copilot CLI, then choose it for Dosi in Settings."
            )));
        }
        if !self.free() {
            if self.queue.len() >= MAX_QUEUED {
                return Err(Error::Busy);
            }
            self.queue.push_back((
                DosiQueued {
                    id: Uuid::now_v7().to_string(),
                    text: text.to_owned(),
                    attachments,
                    spoken,
                },
                context,
            ));
            out.snapshot = true;
            return Ok(());
        }
        self.start_message(None, text, attachments, context, spoken, out)
    }

    pub(crate) fn input_folder(&self) -> PathBuf {
        let owner = match self.chat.book() {
            super::store::Book::Local => None,
            super::store::Book::Shared(user) => Some(user),
        };
        super::attachments::folder(&self.folder, owner)
    }

    pub(crate) fn conversation_id(&self) -> Option<&str> {
        self.chat
            .conversation()
            .map(|conversation| conversation.id.as_str())
    }

    fn start_message(
        &mut self,
        turn: Option<String>,
        text: &str,
        attachments: Vec<super::DosiAttachment>,
        context: Option<String>,
        spoken: bool,
        out: &mut Output,
    ) -> Result<()> {
        let files = if attachments.is_empty() {
            None
        } else {
            Some(super::attachments::for_provider(
                &self.input_folder(),
                &attachments,
            )?)
        };
        self.sync_local_files(out);
        let mut message = self.compose(text, context, spoken);
        if let Some(files) = files {
            if !message.is_empty() {
                message.push_str("\n\n");
            }
            message.push_str(&files);
        }
        let person = turn.is_none().then_some((text, attachments));
        self.begin(turn, person, message, spoken, out);
        Ok(())
    }

    fn compose(&mut self, text: &str, context: Option<String>, spoken: bool) -> String {
        self.wake = false;
        let mut parts = std::mem::take(&mut self.notes);
        parts.extend(context);
        if spoken {
            parts.push(SPOKEN.to_owned());
        }
        if let Some(listening) = &self.listening {
            parts.push(format!(
                "(The person listens to a call now. Its transcript grows in the file \"{}\" of your folder.)",
                listening.name()
            ));
        }
        parts.push(text.to_owned());
        parts.join("\n\n")
    }

    fn advance(&mut self, out: &mut Output) {
        while self.free() {
            if self.saved.on
                && let Some((next, context)) = self.queue.pop_front()
            {
                if let Err(error) = self.start_message(
                    None,
                    &next.text,
                    next.attachments,
                    context,
                    next.spoken,
                    out,
                ) {
                    self.refuse(&next.id, &error.text(), out);
                    continue;
                }
            } else if let Some(ask) = self.chat.asked_here() {
                let (turn, text, attachments, context, spoken) = (
                    ask.turn.clone(),
                    ask.text.clone(),
                    ask.attachments.clone(),
                    ask.context.clone(),
                    ask.spoken,
                );
                self.chat.take(&turn);
                if let Some(reason) = self.refusal() {
                    self.refuse(&turn, &reason, out);
                    continue;
                }
                if let Err(error) =
                    self.start_message(Some(turn.clone()), &text, attachments, context, spoken, out)
                {
                    self.refuse(&turn, &error.text(), out);
                    continue;
                }
            } else if self.saved.on && self.wake {
                self.wake = false;
                self.sync_local_files(out);
                let message = std::mem::take(&mut self.notes).join("\n\n");
                self.begin(None, None, message, false, out);
            }
            return;
        }
    }

    fn has_work(&self) -> bool {
        (self.saved.on && (!self.queue.is_empty() || self.wake)) || self.chat.asked_here().is_some()
    }

    fn refusal(&self) -> Option<crate::text::Text> {
        if !self.saved.on {
            return Some(text!(
                "Dosi is off on {computer}. Turn it on in Settings there.",
                computer = self.chat.computer()
            ));
        }
        self.agent().is_none().then(|| {
            text!(
                "Install Claude Code, Codex, or Copilot CLI, then choose it for Dosi in Settings."
            )
        })
    }

    fn refuse(&mut self, turn: &str, reason: &crate::text::Text, out: &mut Output) {
        let computer = self.chat.computer();
        let conversation = self.chat.current(out);
        let id = conversation.id.clone();
        let notice = DosiItem::failure(turn, reason);
        conversation.place(notice.clone());
        for open in [true, false] {
            if !open {
                out.item(&notice);
                self.chat.write(notice.clone(), out);
            }
            self.chat.append(
                DosiRecord::Turn {
                    conversation: id.clone(),
                    turn: turn.to_owned(),
                    open,
                    computer: computer.clone(),
                    at: conversation::now(),
                },
                out,
            );
        }
        out.snapshot = true;
    }

    fn begin(
        &mut self,
        turn: Option<String>,
        person: Option<(&str, Vec<super::DosiAttachment>)>,
        text: String,
        spoken: bool,
        out: &mut Output,
    ) {
        let Some(agent) = self.agent().filter(|_| self.saved.on) else {
            return;
        };
        let at = conversation::now();
        let retire = self.retire_at(at);
        let computer = self.chat.computer();
        let conversation = self.chat.current(out);
        let turn = turn.unwrap_or_else(|| Uuid::now_v7().to_string());
        let closed = conversation.close_questions(false);
        let earlier = conversation
            .items()
            .filter(|item| {
                item.turn != turn
                    && (!matches!(item.body, DosiBody::Person { .. } | DosiBody::Notice { .. })
                        || matches!(
                            item.body,
                            DosiBody::Notice {
                                tone: DosiTone::Fresh,
                                ..
                            }
                        ))
            })
            .next_back();
        let announce = retire
            && earlier.is_some_and(|item| {
                !matches!(
                    item.body,
                    DosiBody::Notice {
                        tone: DosiTone::Fresh,
                        ..
                    }
                ) && TurnTime::began(item.at).expired(at)
            });
        let fresh = announce.then(|| {
            conversation.push(DosiBody::Notice {
                tone: DosiTone::Fresh,
                text: None,
            })
        });
        let person = conversation.begin(turn.clone(), person);
        let id = conversation.id.clone();
        if retire {
            self.saved
                .conversations
                .retain(|saved| saved.conversation != id);
            self.save();
            self.end_process();
        }
        self.turns += 1;
        self.chat.append(
            DosiRecord::Turn {
                conversation: id.clone(),
                turn,
                open: true,
                computer,
                at,
            },
            out,
        );
        for item in closed.into_iter().chain(fresh).chain(person) {
            out.item(&item);
            self.chat.write(item, out);
        }
        self.phase = Phase::Working;
        self.turn_ran_tool = false;
        self.beat_later();
        out.snapshot = true;
        let effort = effective_effort(self.saved.setup.pick(agent).effort.as_deref(), spoken);
        let key = Key {
            conversation: id,
            agent,
            account: self.account(agent),
            effort,
        };
        let message = self.message(&key, &text, Some(TurnTime::began(at)));
        let reused = self.process.as_mut().is_some_and(|running| {
            running.key == key
                && !running.adapter.per_turn()
                && running
                    .adapter
                    .message(&message)
                    .is_some_and(|line| running.child.write(line))
        });
        if reused {
            if let Some(running) = self.process.as_mut() {
                running.text = text;
                running.resuming = false;
            }
        } else {
            self.end_process();
            self.launch(key, Some(message), text, out);
        }
    }

    pub(crate) fn warm(&mut self, conversation: &str, out: &mut Output) {
        if !self.free() || self.check_fresh() || self.preparing.is_some() {
            return;
        }
        let Some(agent) = self.agent().filter(|_| self.saved.on) else {
            return;
        };
        let effort = effective_effort(self.saved.setup.pick(agent).effort.as_deref(), true);
        let key = Key {
            conversation: conversation.to_owned(),
            agent,
            account: self.account(agent),
            effort,
        };
        let keeps = Adapter::new(agent).is_some_and(|adapter| !adapter.per_turn());
        let known = self.chat.conversation().is_some_and(|open| {
            open.id == conversation
                && self.saved.conversations.iter().any(|saved| {
                    key.matches(saved) && saved.native_conversation_id.is_some() && !saved.retired
                })
        });
        let waits = self
            .process
            .as_ref()
            .is_some_and(|running| running.key == key);
        if keeps && known && !waits {
            self.end_process();
            self.launch(key, None, String::new(), out);
        }
    }

    fn beat_later(&self) {
        if self.chat.shared() {
            self.later(
                BEAT,
                Run::Beat {
                    generation: self.chat.generation(),
                    turns: self.turns,
                },
            );
        }
    }

    fn message(&mut self, key: &Key, text: &str, started: Option<TurnTime>) -> String {
        let Some(conversation) = self.chat.conversation() else {
            return text.to_owned();
        };
        let latest = conversation.latest();
        let known = self
            .saved
            .conversations
            .iter()
            .find(|saved| key.matches(saved))
            .filter(|saved| saved.native_conversation_id.is_some())
            .map(|saved| saved.seen);
        let earlier = |item: &&DosiItem| Some(item.turn.as_str()) != conversation.turn();
        let items: Vec<_> = known.map_or_else(
            || conversation.items().filter(earlier).collect(),
            |seen| {
                conversation
                    .foreign_since(seen)
                    .into_iter()
                    .filter(earlier)
                    .collect()
            },
        );
        let catch_up = context::catch_up(&items, known.is_none(), conversation::now());
        if let Some(saved) = self
            .saved
            .conversations
            .iter_mut()
            .find(|saved| key.matches(saved))
        {
            saved.seen = latest;
            saved.retired = false;
            if started.is_some() {
                saved.last_turn = started;
            }
        } else {
            self.saved.conversations.push(ProviderConversation {
                conversation: key.conversation.clone(),
                agent: key.agent,
                account: key.account.clone(),
                native_conversation_id: None,
                seen: latest,
                last_turn: started,
                retired: false,
            });
            if self.saved.conversations.len() > MAX_CONVERSATIONS {
                self.saved.conversations.remove(0);
            }
        }
        self.save();
        catch_up.map_or_else(
            || text.to_owned(),
            |catch_up| format!("{catch_up}\n\n{text}"),
        )
    }

    fn launch(&mut self, key: Key, message: Option<String>, text: String, out: &mut Output) {
        if message.is_none() {
            self.sync_local_files(out);
        }
        if let Err(error) = self.prepare_folder() {
            self.finish(
                true,
                Some(format!("Dosi's folder is not ready: {error}")),
                out,
            );
            return;
        }
        self.processes += 1;
        let process = self.processes;
        let account = self.saved.setup.pick(key.agent).account;
        let runner = self.runners.runner(key.agent, account);
        self.preparing = Some((process, key, message, text));
        let messages = self.chat.sender();
        tokio::spawn(async move {
            let result = runner.await;
            drop(
                messages
                    .send(Message::Run(Run::Prepared { process, result }))
                    .await,
            );
        });
    }

    fn start(
        &mut self,
        runner: agents::Runner,
        key: Key,
        message: Option<&str>,
        text: String,
        out: &mut Output,
    ) {
        let Some(mut adapter) = Adapter::new(key.agent) else {
            self.finish(true, None, out);
            return;
        };
        let saved = self
            .saved
            .conversations
            .iter_mut()
            .find(|saved| key.matches(saved));
        let known = saved
            .as_ref()
            .and_then(|saved| saved.native_conversation_id.clone());
        let resuming = known.is_some();
        let conversation_id = known.or_else(|| {
            (!adapter.per_turn()).then(|| {
                let id = Uuid::now_v7().to_string();
                if let Some(saved) = saved {
                    saved.native_conversation_id = Some(id.clone());
                }
                id
            })
        });
        self.save();
        let pick = self.saved.setup.pick(key.agent);
        let system_prompt = match &self.skills_text {
            Some(skills) => {
                folder::system_prompt_with_skills(&self.instructions(), &self.memory_text(), skills)
            }
            None => folder::system_prompt(&self.folder, &self.instructions(), &self.memory_text()),
        };
        let launch = adapter.launch(
            &Choice {
                conversation: conversation_id.as_deref(),
                resume: resuming,
                model: pick.model.as_deref(),
                effort: key.effort.as_deref(),
                system_prompt: &system_prompt,
                directory: &self.folder,
            },
            message,
        );
        let mut variables = runner
            .variables
            .into_iter()
            .chain(launch.variables)
            .map(|(name, value)| (name, OsString::from(value)))
            .collect::<Vec<_>>();
        variables.push((TOKEN_VARIABLE.to_owned(), OsString::from(&self.token)));
        let path = runner
            .path
            .or_else(|| std::env::var_os("PATH"))
            .map(|path| {
                let mut folders = std::env::split_paths(&path).collect::<Vec<_>>();
                if let Some(kodosi) = process::executable_folder()
                    && !folders.contains(&kodosi)
                {
                    folders.push(kodosi);
                }
                std::env::join_paths(folders).unwrap_or(path)
            });
        self.processes += 1;
        let spawned = process::spawn(
            self.processes,
            Spawn {
                program: &runner.program,
                arguments: &launch.arguments,
                directory: &self.folder,
                path,
                variables,
                framing: launch.framing,
                input: launch.input,
            },
            self.chat.sender(),
        );
        let agent = key.agent;
        match spawned {
            Ok(child) => {
                if !launch.initial.into_iter().all(|line| child.write(line)) {
                    return self.finish_for(Some(agent), true, None, out);
                }
                if adapter.setting_up() {
                    self.later(SETUP_WAIT, Run::SetupExpired { process: child.id });
                }
                if message.is_none() {
                    self.later(
                        IDLE_LIFE,
                        Run::Idle {
                            process: child.id,
                            turns: self.turns,
                        },
                    );
                }
                self.process = Some(Running {
                    child,
                    adapter,
                    key,
                    text,
                    resuming,
                });
            }
            Err(error) => self.finish_for(Some(agent), true, Some(error.to_string()), out),
        }
    }

    pub(crate) fn handle(&mut self, message: Message, out: &mut Output) {
        match message {
            Message::Written { generation, result } => self.chat.written(generation, result, out),
            Message::Synced { generation, result } => {
                let Some(synced) = self.chat.synced(generation, result, out) else {
                    return;
                };
                self.heard(synced.heard, out);
                if let Some(instructions) = synced.instructions
                    && let Err(error) = self.adopt_instructions(instructions.text.as_deref(), out)
                {
                    tracing::warn!(%error, "Dosi's instructions from another computer were not kept");
                }
                if let Some(memory) = synced.memory {
                    self.migrating_memory = None;
                    if let Err(error) = self.adopt_memory(memory.text.as_deref(), out) {
                        tracing::warn!(%error, "Dosi's memory from another computer was not kept");
                    }
                }
                self.advance(out);
            }
            Message::Saved {
                generation,
                instructions,
                result,
            } => self.chat.saved(generation, instructions, result, out),
            Message::SavedMemory {
                generation,
                memory,
                result,
            } => self.chat.saved_memory(generation, memory, result, out),
            Message::Retry { generation } => self.chat.retry(generation, out),
            Message::Gone { generation, turn } => {
                if self.chat.gone(generation, &turn, out) {
                    self.advance(out);
                }
            }
            Message::Run(run) => self.run(run, out),
        }
    }

    fn heard(&mut self, heard: Vec<Heard>, out: &mut Output) {
        for heard in heard {
            match heard {
                Heard::RecordsLost => {
                    self.migrating_memory = None;
                    self.quiet();
                }
                Heard::Uninstructed => {
                    if let Some(text) = self.store.instructions() {
                        out.save = self.chat.save(SharedInstructions { text: Some(text) });
                    }
                }
                Heard::Unremembered => {
                    let migrated = self.migrating_memory.take();
                    if self.store.memory(self.chat.book()).is_none()
                        && let Some(local) = migrated
                        && self
                            .store
                            .set_memory(self.chat.book(), Some(&local))
                            .is_ok()
                    {
                        self.memory_edited = true;
                        if self.folder.exists() {
                            drop(self.prepare_folder());
                        }
                    }
                    if let Some(text) = self.store.memory(self.chat.book()) {
                        out.save_memory = self.chat.save_memory(SharedMemory { text: Some(text) });
                    }
                }
                Heard::ConversationReplaced => {
                    if self.phase != Phase::Idle {
                        self.end_process();
                        self.phase = Phase::Idle;
                        self.preparing = None;
                    }
                }
                Heard::Stopped(turn) => {
                    let running = self
                        .chat
                        .conversation()
                        .and_then(conversation::Conversation::turn)
                        == Some(turn.as_str());
                    if running && self.phase == Phase::Working {
                        self.stop(out);
                    }
                }
                Heard::Answered(item) => self.go_on(item, out),
            }
        }
    }

    fn run(&mut self, run: Run, out: &mut Output) {
        match run {
            Run::Agents(agents) => {
                if agents != self.agents {
                    self.agents = agents;
                    out.snapshot = true;
                }
            }
            Run::Prepared { process, result } => self.prepared(process, result, out),
            Run::Line { process, line } => self.line(process, &line, out),
            Run::Exited { process, error } => self.exited(process, error, out),
            Run::SetupExpired { process } => {
                if self.process.as_ref().is_some_and(|running| {
                    running.child.id == process && running.adapter.setting_up()
                }) {
                    self.finish(true, None, out);
                }
            }
            Run::Idle { process, turns } => {
                if self.phase == Phase::Idle && self.current(process) && self.turns == turns {
                    self.end_process();
                }
            }
            Run::Late { process, turns } => {
                if self.phase == Phase::Stopping
                    && self.current(process)
                    && self.turns == turns
                    && let Some(running) = self.process.as_mut()
                {
                    running.child.end();
                }
            }
            Run::Flush => self.flush(out),
            Run::Beat { generation, turns } => self.beat(generation, turns, out),
        }
    }

    fn prepared(
        &mut self,
        process: u64,
        result: std::result::Result<agents::Runner, String>,
        out: &mut Output,
    ) {
        if self.preparing.as_ref().map(|(id, ..)| *id) != Some(process) {
            return;
        }
        let Some((_, key, message, text)) = self.preparing.take() else {
            return;
        };
        let wanted = if message.is_some() {
            Phase::Working
        } else {
            Phase::Idle
        };
        if self.phase != wanted {
            return;
        }
        let agent = key.agent;
        match result {
            Ok(runner) => self.start(runner, key, message.as_deref(), text, out),
            Err(error) => self.finish_for(Some(agent), true, Some(error), out),
        }
    }

    fn flush(&mut self, out: &mut Output) {
        let Some(conversation) = self.chat.conversation() else {
            return;
        };
        for id in self.dirty.drain(..) {
            if let Some(item) = conversation.item(&id) {
                out.item(item);
            }
        }
    }

    fn beat(&mut self, generation: u64, turns: u64, out: &mut Output) {
        if generation != self.chat.generation() || turns != self.turns || self.phase == Phase::Idle
        {
            return;
        }
        let computer = self.chat.computer();
        let Some(conversation) = self.chat.conversation() else {
            return;
        };
        let Some(turn) = conversation.turn() else {
            return;
        };
        let record = DosiRecord::Turn {
            conversation: conversation.id.clone(),
            turn: turn.to_owned(),
            open: true,
            computer,
            at: conversation::now(),
        };
        self.chat.append(record, out);
        self.beat_later();
    }

    fn current(&self, process: u64) -> bool {
        self.process
            .as_ref()
            .is_some_and(|running| running.child.id == process)
    }

    fn line(&mut self, process: u64, line: &str, out: &mut Output) {
        let Some(running) = self
            .process
            .as_mut()
            .filter(|running| running.child.id == process)
        else {
            return;
        };
        running.resuming = false;
        let events = running.adapter.parse(line);
        for event in events {
            self.event(event, out);
        }
    }

    fn event(&mut self, event: Event, out: &mut Output) {
        match event {
            Event::Conversation(id) => {
                let Some(key) = self.process.as_ref().map(|running| running.key.clone()) else {
                    return;
                };
                if let Some(known) = self
                    .saved
                    .conversations
                    .iter_mut()
                    .find(|known| key.matches(known))
                    .filter(|known| known.native_conversation_id.as_deref() != Some(id.as_str()))
                {
                    known.native_conversation_id = Some(id);
                    self.save();
                }
            }
            Event::SessionMissing => {
                if let Some(running) = self.process.take() {
                    self.session_missing(running, out);
                }
            }
            Event::Reply(line) => {
                if let Some(running) = &self.process
                    && !running.child.write(line)
                {
                    self.finish(true, None, out);
                }
            }
            Event::TurnEnd { failed, message } => self.finish(failed, message, out),
            event => {
                if self.phase == Phase::Idle {
                    return;
                }
                if matches!(event, Event::ToolStart { .. }) {
                    self.turn_ran_tool = true;
                }
                let Some(applied) = self
                    .chat
                    .conversation_mut()
                    .and_then(|conversation| conversation.apply(event))
                else {
                    return;
                };
                let item = match applied {
                    conversation::Applied::Live(id) => {
                        self.mark(id);
                        return;
                    }
                    conversation::Applied::Item(item) => item,
                };
                self.dirty.retain(|id| *id != item.id);
                out.item(&item);
                if !matches!(
                    item.body,
                    DosiBody::Tool {
                        status: DosiToolStatus::Running,
                        ..
                    }
                ) {
                    self.chat.write(item, out);
                }
            }
        }
    }

    fn mark(&mut self, id: String) {
        if self.dirty.contains(&id) {
            return;
        }
        self.dirty.push(id);
        if self.dirty.len() == 1 {
            self.later(FLUSH_DELAY, Run::Flush);
        }
    }

    fn finish(&mut self, failed: bool, message: Option<String>, out: &mut Output) {
        let provider = self.process.as_ref().map(|running| running.key.agent);
        self.finish_for(provider, failed, message, out);
    }

    fn finish_for(
        &mut self,
        provider: Option<Agent>,
        failed: bool,
        message: Option<String>,
        out: &mut Output,
    ) {
        // A failed server can still send an idle event without a turn identifier.
        if failed {
            self.end_process();
        }
        if self.phase == Phase::Idle {
            return;
        }
        let interrupted = self.phase == Phase::Stopping;
        self.phase = Phase::Idle;
        self.preparing = None;
        let computer = self.chat.computer();
        let Some(conversation) = self.chat.conversation_mut() else {
            return;
        };
        if let Some(work) = self.saved.last_turn(&conversation.id) {
            work.active = conversation::now();
            self.store.save(&self.saved);
        }
        let mut settled = conversation.settle(interrupted);
        self.dirty
            .retain(|id| !settled.iter().any(|item| item.id == *id));
        let notice = if interrupted {
            Some(DosiBody::Notice {
                tone: DosiTone::Stopped,
                text: None,
            })
        } else if failed {
            let tone = message
                .as_deref()
                .map_or(DosiTone::Failed, conversation::tone);
            Some(DosiBody::Notice {
                tone,
                text: message.map(|message| {
                    let text = conversation::clip(message.trim(), 2000);
                    if tone == DosiTone::SignIn
                        && let Some(agent) = provider
                    {
                        let name = agent.label();
                        if computer.is_empty() {
                            return format!("{name}\n{text}");
                        }
                        return format!("{name} · {computer}\n{text}");
                    }
                    text
                }),
            })
        } else {
            None
        };
        if let Some(body) = notice {
            settled.push(conversation.push(body));
        }
        let closing = conversation.turn().map(|turn| DosiRecord::Turn {
            conversation: conversation.id.clone(),
            turn: turn.to_owned(),
            open: false,
            computer,
            at: conversation::now(),
        });
        conversation.end();
        for item in settled {
            out.item(&item);
            self.chat.write(item, out);
        }
        if let Some(closing) = closing {
            self.chat.append(closing, out);
        }
        out.snapshot = true;
        self.sync_files(true, out);
        if std::mem::take(&mut self.restart) {
            self.end_process();
        }
        if self.has_work() {
            self.advance(out);
        } else if let Some(running) = self
            .process
            .as_ref()
            .filter(|running| !running.adapter.per_turn())
        {
            self.later(
                IDLE_LIFE,
                Run::Idle {
                    process: running.child.id,
                    turns: self.turns,
                },
            );
        }
    }

    fn session_missing(&mut self, mut running: Running, out: &mut Output) {
        running.child.end();
        if let Some(saved) = self
            .saved
            .conversations
            .iter_mut()
            .find(|saved| running.key.matches(saved))
        {
            saved.native_conversation_id = None;
        }
        self.save();
        match self.phase {
            Phase::Working => {
                let message = self.message(&running.key, &running.text, None);
                self.launch(running.key, Some(message), running.text, out);
            }
            Phase::Stopping => self.finish(false, None, out),
            Phase::Idle => {}
        }
    }

    fn exited(&mut self, process: u64, error: Option<String>, out: &mut Output) {
        if !self.current(process) {
            return;
        }
        let Some(mut running) = self.process.take() else {
            return;
        };
        if self.phase == Phase::Idle {
            return;
        }
        let missing = error.as_deref().is_some_and(|error| {
            let lower = error.to_ascii_lowercase();
            lower.contains("no conversation found") || lower.contains("session not found")
        });
        if running.resuming && missing {
            return self.session_missing(running, out);
        }
        let agent = running.key.agent;
        match running.adapter.ended() {
            Some(Event::TurnEnd { failed, message }) => {
                self.finish_for(Some(agent), failed, message.or(error), out);
            }
            // A provider can run a prompt before sending its first reply.
            _ => {
                let reason = error.unwrap_or_else(|| {
                    text!("Dosi lost contact with the agent. Check what ran before sending again.")
                        .to_string()
                });
                self.finish_for(Some(agent), true, Some(reason), out);
            }
        }
    }

    pub(crate) fn stop(&mut self, out: &mut Output) {
        if self.phase == Phase::Idle {
            self.chat.stop_remote(out);
            return;
        }
        if self.phase != Phase::Working {
            return;
        }
        self.phase = Phase::Stopping;
        out.snapshot = true;
        if self.preparing.take().is_some() {
            self.finish(false, None, out);
            return;
        }
        let turns = self.turns;
        let Some(running) = self.process.as_mut() else {
            self.finish(false, None, out);
            return;
        };
        let asked = running
            .adapter
            .interrupt()
            .is_some_and(|line| running.child.write(line));
        if asked {
            let process = running.child.id;
            self.later(STOP_GRACE, Run::Late { process, turns });
        } else {
            running.child.end();
        }
    }

    pub(crate) fn unqueue(&mut self, id: &str, out: &mut Output) -> Result<()> {
        let before = self.queue.len();
        self.queue.retain(|(queued, _)| queued.id != id);
        if self.queue.len() < before {
            out.snapshot = true;
            return Ok(());
        }
        self.chat.take_back(id, out)
    }

    pub(crate) fn answer(
        &mut self,
        item: &str,
        choices: Vec<String>,
        out: &mut Output,
    ) -> Result<()> {
        let (answered, here) = self.chat.answer(item, choices, out)?;
        if here {
            self.go_on(answered, out);
            self.advance(out);
        }
        Ok(())
    }

    fn go_on(&mut self, answered: DosiItem, out: &mut Output) {
        if !self.saved.on {
            return;
        }
        let DosiBody::Question {
            question,
            options,
            keys,
            terminal: session,
            answer: Some(choices),
            ..
        } = answered.body
        else {
            return;
        };
        let (picked, own): (Vec<_>, Vec<_>) = choices
            .into_iter()
            .partition(|choice| options.contains(choice));
        let with = if picked.is_empty() {
            String::new()
        } else {
            format!(" with {}", picked.join(", "))
        };
        let words = own.first().map_or_else(String::new, |own| {
            let and = if picked.is_empty() { "" } else { " and" };
            format!("{and} in their own words: \"{own}\"")
        });
        let note = format!("The person answered \"{question}\"{with}{words}");
        if let Some(session) = session {
            let typed = picked
                .iter()
                .map(|choice| {
                    let index = options.iter().position(|option| option == choice);
                    index.and_then(|index| keys.get(index)).unwrap_or(choice)
                })
                .collect::<Vec<_>>();
            for text in &typed {
                out.typing.push(Typing {
                    session: session.clone(),
                    text: format!("{text}\r"),
                });
            }
            let typed = if typed.is_empty() {
                "nothing".to_owned()
            } else {
                typed
                    .iter()
                    .map(|text| format!("\"{text}\" and Enter"))
                    .collect::<Vec<_>>()
                    .join(", then ")
            };
            self.notes.push(format!(
                "{note}. Kodosi typed {typed} in the session {session}."
            ));
            if own.is_empty() {
                return;
            }
        } else {
            self.notes.push(format!("{note}."));
        }
        self.wake = true;
    }

    pub(crate) fn ask(
        &mut self,
        token: &str,
        question: String,
        options: Vec<String>,
        keys: Vec<String>,
        multiple: bool,
        session: Option<String>,
        out: &mut Output,
    ) -> Result<()> {
        if token != self.token || self.phase != Phase::Working {
            return Err(Error::Invalid(
                "Only Dosi in the Kodosi app asks with buttons. Ask in your answer.".to_owned(),
            ));
        }
        let conversation = self
            .chat
            .conversation_mut()
            .ok_or_else(|| Error::Refused(text!("Dosi has no conversation.")))?;
        let item = conversation.push(DosiBody::Question {
            question,
            options,
            keys,
            multiple,
            terminal: session,
            answer: None,
        });
        out.item(&item);
        self.chat.write(item, out);
        Ok(())
    }

    pub(crate) fn renew(&mut self, out: &mut Output) {
        self.quiet();
        self.chat.renew(out);
    }

    pub(crate) fn turn(&mut self, on: bool, out: &mut Output) {
        if self.saved.on == on {
            return;
        }
        self.saved.on = on;
        self.save();
        if !on {
            self.hang_up(false, out);
            self.queue.clear();
            self.notes.clear();
            self.wake = false;
            if self.phase == Phase::Working {
                self.stop(out);
            }
            self.chat.close_own_questions(out);
        }
        out.snapshot = true;
        self.advance(out);
    }

    pub(crate) fn configure(&mut self, change: &AgentChoiceChange, out: &mut Output) -> Result<()> {
        let agent = match change {
            AgentChoiceChange::Tab { agent } => *agent,
            AgentChoiceChange::Pick(pick) => Some(pick.agent),
            AgentChoiceChange::View { .. } => {
                return Err(Error::Invalid("Dosi has no terminal to open.".to_owned()));
            }
        };
        if agent.is_some_and(|agent| !AGENTS.contains(&agent)) {
            return Err(Error::Refused(text!("Dosi cannot run on that agent.")));
        }
        let used = |engine: &Self| engine.agent().map(|agent| engine.saved.setup.pick(agent));
        let before = used(self);
        self.saved.setup.apply(change);
        if used(self) != before {
            self.restart_process();
        }
        self.save();
        self.refresh_agents();
        out.snapshot = true;
        Ok(())
    }

    fn restart_process(&mut self) {
        if self.phase == Phase::Idle {
            self.end_process();
        } else {
            self.restart = true;
        }
    }

    pub(crate) fn read_instructions(&mut self, out: &mut Output) -> DosiInstructions {
        self.sync_local_files(out);
        DosiInstructions {
            text: self.instructions(),
            edited: self.edited,
        }
    }

    pub(crate) fn write_instructions(
        &mut self,
        text: Option<&str>,
        out: &mut Output,
    ) -> Result<DosiInstructions> {
        let text = normalized_soul(text);
        self.adopt_instructions(text.as_deref(), out)?;
        out.save = self.chat.save(SharedInstructions { text });
        Ok(DosiInstructions {
            text: self.instructions(),
            edited: self.edited,
        })
    }

    fn adopt_instructions(&mut self, text: Option<&str>, out: &mut Output) -> Result<()> {
        if self.store.instructions().as_deref() == text {
            return Ok(());
        }
        self.store.set_instructions(text)?;
        self.edited = text.is_some();
        self.oversized_soul = false;
        self.prepare_folder()?;
        self.restart_process();
        out.snapshot = true;
        Ok(())
    }

    pub(crate) fn read_memory(&mut self, out: &mut Output) -> DosiInstructions {
        self.sync_local_files(out);
        DosiInstructions {
            text: self.memory_text(),
            edited: self.memory_edited,
        }
    }

    pub(crate) fn write_memory(
        &mut self,
        text: Option<&str>,
        out: &mut Output,
    ) -> Result<DosiInstructions> {
        if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
            check_memory(text)?;
        }
        let text = normalized_memory(text);
        self.adopt_memory(text.as_deref(), out)?;
        out.save_memory = self.chat.save_memory(SharedMemory { text });
        Ok(DosiInstructions {
            text: self.memory_text(),
            edited: self.memory_edited,
        })
    }

    fn adopt_memory(&mut self, text: Option<&str>, out: &mut Output) -> Result<()> {
        if self.store.memory(self.chat.book()).as_deref() == text {
            return Ok(());
        }
        self.store.set_memory(self.chat.book(), text)?;
        self.memory_edited = text.is_some();
        self.oversized_memory = false;
        self.prepare_folder()?;
        self.restart_process();
        out.snapshot = true;
        Ok(())
    }

    /// Only the person starts it, in the app: everyone in a call must know that it is written down.
    pub(crate) fn listen(
        &mut self,
        source: &str,
        offset_minutes: i16,
        notes: bool,
        room: bool,
        app: CancellationToken,
        out: &mut Output,
    ) -> Result<(DosiListen, PathBuf)> {
        if !self.saved.on {
            return Err(Error::Refused(text!(
                "Dosi is off on this computer. Turn it on in Settings."
            )));
        }
        if self.agent().is_none() {
            return Err(Error::Refused(text!(
                "Install Claude Code, Codex, or Copilot CLI, then choose it for Dosi in Settings."
            )));
        }
        if self.listening.is_some() {
            return Err(Error::Refused(text!("Dosi listens to a call already.")));
        }
        let folder = self.folder().map_err(Error::Io)?;
        let listening = Listening::start(
            &folder,
            source,
            conversation::now(),
            offset_minutes,
            notes,
            room,
            app,
        )
        .map_err(Error::Io)?;
        let started = (listening.state(), listening.path().to_owned());
        self.listening = Some(listening);
        out.snapshot = true;
        Ok(started)
    }

    pub(crate) fn hear_call(
        &mut self,
        call: &str,
        side: ListenSide,
        words: Vec<ListenWord>,
        until: u32,
        out: &mut Output,
    ) -> Result<()> {
        let Some(listening) = self
            .listening
            .as_mut()
            .filter(|listening| listening.is(call))
        else {
            return Ok(());
        };
        listening.hear(side, words, until).map_err(Error::Io)?;
        if listening.is_over(conversation::now()) {
            self.hang_up(true, out);
        }
        Ok(())
    }

    pub(crate) fn end_call(&mut self, call: &str, out: &mut Output) {
        if self
            .listening
            .as_ref()
            .is_some_and(|listening| listening.is(call))
        {
            self.hang_up(true, out);
        }
    }

    pub(crate) fn end_call_without_its_app(&mut self, out: &mut Output) {
        if self
            .listening
            .as_ref()
            .is_some_and(Listening::has_lost_its_app)
        {
            self.hang_up(true, out);
        }
    }

    /// With `ask`, Dosi gets the person's request for the notes when they want them and Dosi is on.
    fn hang_up(&mut self, ask: bool, out: &mut Output) {
        let Some(listening) = self.listening.take() else {
            return;
        };
        out.snapshot = true;
        match listening.finish() {
            Ended::Empty(file) => out.gone = Some(file),
            Ended::Transcript { name, notes, room } => {
                if ask && notes && self.saved.on {
                    let request = if room {
                        text!("Write the notes of the meeting from “{file}”.", file = name)
                    } else {
                        text!("Write the notes of the call from “{file}”.", file = name)
                    }
                    .in_language(crate::text::language());
                    if let Err(error) = self.send(&request, Vec::new(), None, None, false, out) {
                        tracing::warn!(%error, "Dosi did not get the request for a call's notes");
                    }
                }
            }
        }
    }

    pub(crate) fn search(&self, words: &str) -> Vec<DosiFound> {
        self.chat
            .conversation()
            .map_or_default(|conversation| conversation.search(words))
    }

    pub(crate) fn read(&self, id: &str) -> Result<Vec<DosiFound>> {
        self.chat
            .conversation()
            .and_then(|conversation| conversation.read(id))
            .ok_or_else(|| {
                Error::Invalid("That message is not in Dosi's retained conversation.".to_owned())
            })
    }

    pub(crate) fn page(&self, before: &str) -> DosiPage {
        self.chat.page(before)
    }

    pub(crate) fn nudge(&mut self, sequence: Option<u64>, out: &mut Output) {
        self.chat.nudge(sequence, out);
    }

    pub(crate) fn retry_now(&mut self, out: &mut Output) {
        self.check_fresh();
        self.chat.retry_now(out);
    }

    pub(crate) fn check_fresh(&mut self) -> bool {
        self.retire_at(conversation::now())
    }

    fn retire_at(&mut self, now: i64) -> bool {
        if self.phase != Phase::Idle || !self.saved.on || self.chat.remote().is_some() {
            return false;
        }
        let Some(chat) = self.chat.conversation() else {
            return false;
        };
        let already_retired = self
            .saved
            .conversations
            .iter()
            .any(|s| s.conversation == chat.id && s.retired);
        if !already_retired {
            let Some(work) = self.saved.last_turn(&chat.id) else {
                return false;
            };
            if !work.expired(now) {
                return false;
            }
            for saved in self
                .saved
                .conversations
                .iter_mut()
                .filter(|s| s.conversation == chat.id)
            {
                saved.last_turn = None;
                saved.retired = true;
            }
            self.save();
        }
        self.preparing = None;
        self.end_process();
        true
    }

    fn end_process(&mut self) {
        if let Some(mut running) = self.process.take() {
            running.child.end();
        }
    }

    /// Gives the file of a call with no words, which is gone. A call ends with the host and asks
    /// for no notes, since Dosi's agent ends too.
    pub(crate) fn shutdown(&mut self) -> Option<PathBuf> {
        let mut out = Output::default();
        self.hang_up(false, &mut out);
        if let Some(running) = self.process.take() {
            running.child.end_now();
        }
        out.gone
    }
}

fn mirrored_text(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\n")
    }
}

fn normalized_soul(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|text| !text.is_empty() && *text != folder::DEFAULT_SOUL.trim())
        .map(str::to_owned)
}

fn normalized_memory(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|text| folder::has_memory_content(text))
        .map(str::to_owned)
}

enum LocalFileEdit {
    Unchanged,
    Changed(String, String),
    TooLarge,
    Invalid,
}

fn effective_effort(configured: Option<&str>, spoken: bool) -> Option<String> {
    if !spoken {
        return configured.map(str::to_owned);
    }
    match configured {
        Some("none" | "minimal") => configured.map(str::to_owned),
        _ => Some(SPOKEN_EFFORT.to_owned()),
    }
}

fn read_edited_file(
    path: &Path,
    mirrored_hash: Option<&str>,
    adopt_without_mirror: bool,
    max_bytes: usize,
    max_lines: Option<usize>,
) -> LocalFileEdit {
    use std::io::Read as _;

    let Ok(file) = std::fs::File::open(path) else {
        return LocalFileEdit::Unchanged;
    };
    let mut text = String::new();
    match file
        .take(u64::try_from(max_bytes + 1).unwrap_or(u64::MAX))
        .read_to_string(&mut text)
    {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            return LocalFileEdit::Invalid;
        }
        Err(_) => return LocalFileEdit::Unchanged,
    }
    if text.len() > max_bytes || max_lines.is_some_and(|max| memory_lines(&text) > max) {
        return LocalFileEdit::TooLarge;
    }
    if text.contains('\0') {
        return LocalFileEdit::Invalid;
    }
    let hash = crate::hex::sha256_hex(text.as_bytes());
    if mirrored_hash == Some(hash.as_str()) {
        return LocalFileEdit::Unchanged;
    }
    if mirrored_hash.is_none() && !adopt_without_mirror {
        return LocalFileEdit::Unchanged;
    }
    LocalFileEdit::Changed(text, hash)
}

async fn prepare(
    launcher: &Arc<Launcher>,
    shell: &Path,
    home: &Path,
    agent: Agent,
    account: Option<&str>,
) -> std::result::Result<agents::Runner, String> {
    let find = |catalog: &agents::AgentCatalog| {
        let info = catalog
            .agents
            .iter()
            .find(|info| info.agent == agent)
            .filter(|info| info.installed)
            .ok_or_else(|| format!("{} is not installed on this computer.", agent.label()))?;
        account
            .and_then(|name| info.accounts.iter().find(|account| account.name == name))
            .or_else(|| info.accounts.first())
            .cloned()
            .ok_or_else(|| format!("{} has no account.", agent.label()))
    };
    let catalog = launcher.known_catalog(false).await?;
    let account = match find(&catalog) {
        Ok(account) => account,
        Err(_) => find(&launcher.known_catalog(true).await?)?,
    };
    agents::runner(shell, home, agent, &account)
        .await
        .ok_or_else(|| format!("{} is not installed on this computer.", agent.label()))
}
