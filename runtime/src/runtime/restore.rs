use std::{
    collections::{BTreeMap, HashSet},
    io::{self, Read as _},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

use crate::{
    agents::{Agent, Notes},
    terminal::TerminalSession,
    worktree::Worktree,
};

use super::saver::{SaveState, Saver};

const FILE: &str = "terminals.json";
const UPDATING: &str = "updating.json";
const UPDATE_RETURN: Duration = Duration::from_mins(10);
const MOST_BYTES: usize = super::MAX_SESSIONS * 64 * 1024;
const SCREENS: &str = "screens";
const SCREEN_MOST_BYTES: usize = 1024 * 1024;
const RESTORED: &[u8] = b"\x1b]8;;\x1b\\\x1b[0m\r\n\x1b[2mRestored\x1b[0m\r\n";
const ENDED_GRACE: Duration = Duration::from_secs(10);
const ASK_AGAIN: Duration = Duration::from_secs(10);
const ASK_AGAIN_KNOWN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Saved {
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharing: Option<Sharing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub canvas: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_settings: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Agent>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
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

impl Sharing {
    pub(super) fn of(
        owner: Option<&String>,
        project: Option<&String>,
        people: &[String],
    ) -> Option<Self> {
        let owner = owner?.clone();
        (project.is_some() || !people.is_empty()).then(|| Self {
            owner,
            project: project.cloned(),
            people: people.to_vec(),
        })
    }
}

pub(super) struct Restore {
    screens: PathBuf,
    updating: PathBuf,
    updated: bool,
    can_prune: bool,
    pending: Vec<Saved>,
    pub starting: BTreeMap<Uuid, Saved>,
    requested: Vec<Saved>,
    save_rejected: bool,
    saver: Saver,
}

fn read_terminals(path: &Path) -> io::Result<Vec<Saved>> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MOST_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MOST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the list of terminals is too large",
        ));
    }
    Ok(serde_json::from_slice(&bytes)?)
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
        let updated = std::fs::remove_file(&updating).is_ok()
            && can_prune
            && marker.is_some_and(|record| {
                came_back(record.at, crate::identity::now_ms())
                    && fingerprint(&pending).is_ok_and(|id| id == record.manifest)
            });
        Self {
            screens: data_root.join(SCREENS),
            updating,
            updated,
            can_prune,
            requested: pending.clone(),
            // A failed read prevents pruning. Leave that list untouched while
            // idle. Only an unsaved change can hold up an update.
            save_rejected: false,
            pending,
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
        if !update || !self.ready_for_update() || self.requested.is_empty() {
            return;
        }
        let written = fingerprint(&self.requested)
            .and_then(|manifest| {
                serde_json::to_vec(&Updating {
                    at: crate::identity::now_ms(),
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
        // An account can prefix the command with an environment assignment.
        // Only Claude's own attach command reconnects to uninterrupted work.
        let mut tail = saved.line.as_deref()?.rsplit(' ');
        if matches!(
            (tail.next(), tail.next(), tail.next()),
            (Some(id), Some("attach"), Some(name)) if !id.is_empty() && name == Agent::Claude.program()
        ) {
            return None;
        }
        Some(if self.updated {
            Unfinished::Continue
        } else {
            Unfinished::Offer
        })
    }

    pub(super) fn take(&mut self) -> Vec<Saved> {
        std::mem::take(&mut self.pending)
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
        super::keep_files(data_root, files).await;
    }

    pub(super) fn save(&mut self, live: Vec<Saved>) {
        let terminals = self
            .pending
            .iter()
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

    pub(super) fn screen_file(&self, id: Uuid) -> PathBuf {
        self.screens.join(id.to_string())
    }

    fn prune_screens(&self) {
        let saved = self
            .requested
            .iter()
            .map(|terminal| terminal.id)
            .collect::<HashSet<_>>();
        for file in std::fs::read_dir(&self.screens)
            .into_iter()
            .flatten()
            .flatten()
        {
            let id = file
                .file_name()
                .to_str()
                .and_then(|name| Uuid::parse_str(name).ok());
            if !id.is_some_and(|id| saved.contains(&id)) {
                drop(std::fs::remove_file(file.path()));
            }
        }
    }

    pub(super) fn keep_screens(&self, screens: Vec<(Uuid, Vec<u8>)>) {
        if self.can_prune && self.ready_for_update() {
            self.prune_screens();
        }
        for (id, screen) in screens {
            let screen = newest_lines(&screen, SCREEN_MOST_BYTES);
            if screen.is_empty() {
                continue;
            }
            if let Err(error) = kodosi_os::fs::write_private(&self.screen_file(id), screen) {
                tracing::warn!(%error, "could not save the screen of a terminal");
            }
        }
    }

    pub(super) fn forget_screen(&self, id: Uuid) {
        drop(std::fs::remove_file(self.screen_file(id)));
    }
}

pub(super) fn newest_lines(screen: &[u8], most: usize) -> &[u8] {
    if screen.len() <= most {
        return screen;
    }
    let start = screen.len() - most;
    screen[start..]
        .windows(2)
        .position(|pair| pair == b"\r\n")
        .map_or(&[], |line| &screen[start + line + 2..])
}

pub(super) fn earlier_screen(file: &Path) -> Vec<u8> {
    let mut screen = Vec::new();
    let read = std::fs::File::open(file).and_then(|file| {
        file.take(SCREEN_MOST_BYTES as u64 + 1)
            .read_to_end(&mut screen)
    });
    if read.is_err() || screen.is_empty() || screen.len() > SCREEN_MOST_BYTES {
        return Vec::new();
    }
    screen.extend_from_slice(RESTORED);
    screen
}

#[derive(Debug)]
pub(super) struct AgentLine {
    pub(super) line: String,
    pub(super) named: bool,
}

pub(super) async fn agent_line(
    terminal: TerminalSession,
    program: String,
    home: PathBuf,
    notes: Notes,
    folder: Option<PathBuf>,
    changed: crate::agents::AgentSettings,
) -> Option<AgentLine> {
    let agent = Agent::named(&program)?;
    let Some((_, variable)) = agent.home() else {
        return match server_line(&terminal, &notes, &changed).await {
            Some(line) => Some(line),
            None => app_line(&terminal, &notes, &changed).await,
        };
    };
    let foreground = terminal.foreground(variable).await.unwrap_or_default();
    let account = agent.account_folder(&home, account_variable(foreground.variable, variable))?;
    let attached = |session: &str| {
        Some(AgentLine {
            line: attach_line(
                &crate::agents::account_command(agent, &home, &account),
                session,
            ),
            named: true,
        })
    };
    if agent == Agent::Claude
        && let [_, action, session] = foreground.arguments.as_slice()
        && action == "attach"
    {
        return attached(session);
    }
    let command = restart_command(
        agent,
        &home,
        &account,
        &foreground.arguments,
        &changed,
        &notes,
    );
    if agent == Agent::Copilot
        && let Some(folder) = &folder
    {
        super::commands::allow_copilot_link(account.clone(), folder.clone()).await;
    }
    let conversation = match (terminal.chat.conversation().await, foreground.group) {
        (Some(conversation), _) => Some(conversation),
        (None, Some(group)) => {
            crate::provider::shown_conversation(agent, account.clone(), group, folder.clone()).await
        }
        (None, None) => None,
    };
    if agent == Agent::Claude
        && let Some(conversation) = &conversation
        && let Some(session) =
            crate::provider::claude_background(account.clone(), folder, conversation.clone()).await
    {
        return attached(&session);
    }
    resume_line(agent, &command, conversation.as_deref()).map(|line| AgentLine {
        line,
        named: conversation.is_some(),
    })
}

fn attach_line(command: &str, session: &str) -> String {
    let short = session.split('-').next().unwrap_or(session);
    format!("{command} attach {short}")
}

async fn app_line(
    terminal: &TerminalSession,
    notes: &Notes,
    changed: &crate::agents::AgentSettings,
) -> Option<AgentLine> {
    let conversation = terminal.chat.app_conversation().await?;
    let foreground = terminal
        .foreground(crate::agents::CONTEXT_VARIABLE)
        .await
        .ok()?;
    let line = resumed_app_line(&foreground.arguments, changed, &conversation, &notes.shell)?;
    Some(AgentLine { line, named: true })
}

pub(super) fn resumed_app_line(
    arguments: &[String],
    changed: &crate::agents::AgentSettings,
    conversation: &str,
    shell: &Path,
) -> Option<String> {
    let (program, rest) = arguments.split_first()?;
    if Path::new(program).file_name()? != Agent::Antigravity.program() {
        return None;
    }
    let (replaced, chosen) = chosen_since(changed, false);
    let mut words = vec![program.clone()];
    words.extend(without(
        rest,
        &[
            &[
                "-r",
                "--resume",
                "--conversation",
                "-i",
                "--prompt-interactive",
            ],
            &replaced[..],
        ]
        .concat(),
        &["-c", "--continue"],
    ));
    words.extend(chosen);
    words.extend(resume_words(Agent::Antigravity, Some(conversation))?);
    Some(
        words
            .iter()
            .map(|word| crate::agents::as_shell_word(shell, word))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

async fn server_line(
    terminal: &TerminalSession,
    notes: &Notes,
    changed: &crate::agents::AgentSettings,
) -> Option<AgentLine> {
    let conversation = terminal.chat.conversation().await?;
    let foreground = terminal
        .foreground(crate::agents::CONTEXT_VARIABLE)
        .await
        .ok()?;
    let line = resumed_server_line(&foreground.arguments, changed, &conversation, &notes.shell)?;
    Some(AgentLine { line, named: true })
}

pub(super) fn resumed_server_line(
    arguments: &[String],
    changed: &crate::agents::AgentSettings,
    conversation: &str,
    shell: &Path,
) -> Option<String> {
    let [program, action, rest @ ..] = arguments else {
        return None;
    };
    if Path::new(program).file_name()? != "kodosi" || action != "acp" {
        return None;
    }
    let (options, server) = rest.split_at(rest.iter().position(|word| word == "--")?);
    let (replaced, chosen) = chosen_since(changed, true);
    let mut words = vec![
        program.clone(),
        action.clone(),
        "--resume".to_owned(),
        conversation.to_owned(),
    ];
    words.extend(without(
        options,
        &[&["--resume", "--prompt"], &replaced[..]].concat(),
        &[],
    ));
    words.extend(chosen);
    words.extend(server.iter().cloned());
    Some(
        words
            .iter()
            .map(|word| crate::agents::as_shell_word(shell, word))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn chosen_since(
    changed: &crate::agents::AgentSettings,
    server: bool,
) -> (Vec<&'static str>, Vec<String>) {
    let mut replaced = Vec::new();
    let mut chosen = Vec::new();
    for (flag, value) in [("--model", &changed.model), ("--effort", &changed.effort)] {
        if let Some(value) = value {
            replaced.push(flag);
            chosen.extend([flag.to_owned(), value.clone()]);
        }
    }
    let mode = match changed.permissions.filter(|_| server) {
        Some(crate::agents::Permissions::Ask) => vec!["--mode=".to_owned()],
        Some(crate::agents::Permissions::Auto) => vec!["--mode".to_owned(), "auto".to_owned()],
        _ => Vec::new(),
    };
    if !mode.is_empty() {
        replaced.push("--mode");
        chosen.extend(mode);
    }
    (replaced, chosen)
}

fn without(words: &[String], valued: &[&str], bare: &[&str]) -> Vec<String> {
    let mut kept = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if bare.contains(&word.as_str()) {
            continue;
        }
        let (flag, joined) = word
            .split_once('=')
            .map_or((word.as_str(), false), |(flag, _)| (flag, true));
        if !valued.contains(&flag) {
            kept.push(word.clone());
        } else if !joined {
            words.next();
        }
    }
    kept
}

#[derive(Debug, Default)]
pub(super) struct Conversation {
    line: Option<String>,
    listing: Option<String>,
    quiet_settings: Option<PathBuf>,
    ended: Option<Instant>,
    asking: bool,
    asked: Option<Instant>,
}

impl Conversation {
    pub(super) fn ask(&mut self, now: Instant) -> bool {
        let wait = if self.line.is_some() {
            ASK_AGAIN_KNOWN
        } else {
            ASK_AGAIN
        };
        if self.asking
            || self
                .asked
                .is_some_and(|asked| now.duration_since(asked) < wait)
        {
            return false;
        }
        self.asking = true;
        self.asked = Some(now);
        true
    }

    pub(super) fn found(&mut self, line: Option<AgentLine>) {
        self.asking = false;
        match line {
            Some(AgentLine { line, named: true }) => {
                self.line = Some(line);
                self.ended = None;
            }
            Some(AgentLine { line, named: false }) => self.listing = Some(line),
            None => {}
        }
    }

    pub(super) fn choices_changed(&mut self) {
        self.asked = None;
    }

    pub(super) fn program_changed(
        &mut self,
        ended: bool,
        now: Instant,
        quiet_settings: Option<PathBuf>,
    ) {
        self.asked = None;
        self.listing = None;
        if ended && self.line.is_some() {
            self.ended.get_or_insert(now);
            self.quiet_settings = quiet_settings;
        } else {
            self.line = None;
            self.quiet_settings = None;
            self.ended = None;
        }
    }

    fn line(&self, now: Instant) -> Option<&str> {
        self.line.as_deref().filter(|_| {
            self.ended
                .is_none_or(|ended| now.duration_since(ended) < ENDED_GRACE)
        })
    }

    pub(super) fn quiet_settings(&self, now: Instant) -> Option<PathBuf> {
        self.line(now).and_then(|_| self.quiet_settings.clone())
    }
}

pub(super) fn chosen_line(
    fresh: Option<AgentLine>,
    known: &Conversation,
    now: Instant,
) -> Option<String> {
    match fresh {
        Some(fresh) if fresh.named => Some(fresh.line),
        fresh => known
            .line(now)
            .map(str::to_owned)
            .or_else(|| fresh.map(|fresh| fresh.line))
            .or_else(|| known.listing.clone()),
    }
}

pub(super) fn account_variable(shown: Option<String>, name: &str) -> Option<String> {
    shown.or_else(|| cfg!(windows).then(|| std::env::var(name).ok()).flatten())
}

pub(super) fn restart_command(
    agent: Agent,
    home: &Path,
    account: &Path,
    arguments: &[String],
    changed: &crate::agents::AgentSettings,
    notes: &Notes,
) -> String {
    let mut words = vec![crate::agents::account_command(agent, home, account)];
    // A resume through Codex's server keeps the original permissions and rejects permission flags.
    let through_server = agent == Agent::Codex && notes.codex_servers.is_some();
    words.extend(agent.chosen(arguments, changed, !through_server));
    agent.with_context(&words.join(" "), notes)
}

pub(super) fn usual_line(program: &str, notes: &Notes) -> Option<String> {
    let agent = Agent::named(program)?;
    resume_line(agent, &agent.with_context(agent.program(), notes), None)
}

pub(super) fn resume_line(
    agent: Agent,
    command: &str,
    conversation: Option<&str>,
) -> Option<String> {
    let words = resume_words(agent, conversation)?;
    Some(format!("{command} {}", words.join(" ")))
}

pub(super) fn resume_words(agent: Agent, conversation: Option<&str>) -> Option<Vec<String>> {
    Some(match (agent, conversation) {
        (Agent::Claude | Agent::Antigravity, Some(id)) => {
            vec!["--resume".to_owned(), id.to_owned()]
        }
        (Agent::Copilot, Some(id)) => vec![format!("--resume={id}")],
        (Agent::Codex, Some(id)) => vec!["resume".to_owned(), id.to_owned()],
        (Agent::Claude | Agent::Copilot, None) => vec!["--resume".to_owned()],
        (Agent::Codex, None) => vec!["resume".to_owned()],
        (Agent::Cursor | Agent::Opencode, _) | (Agent::Antigravity, None) => return None,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn busy_session() -> Saved {
        serde_json::from_value(serde_json::json!({
            "id": Uuid::now_v7(), "name": "Build", "busy": true, "line": "agent"
        }))
        .unwrap()
    }

    #[test]
    fn only_an_update_in_the_recent_past_can_resume_an_agent() {
        let window = u64::try_from(UPDATE_RETURN.as_millis()).unwrap();
        let now = window * 2;
        assert!(came_back(now, now));
        assert!(came_back(now - window, now));
        assert!(!came_back(now - window - 1, now));
        assert!(!came_back(now + 1, now));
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
        let restored = Restore::load(root.path());
        assert_eq!(restored.unfinished(&session), Some(Unfinished::Continue));
        let attached = Saved {
            line: Some(attach_line(
                "env 'CLAUDE_CONFIG_DIR=/accounts/work tree' claude",
                "90e54ff0-6148-45ac-8631-db0debe78ccd",
            )),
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
