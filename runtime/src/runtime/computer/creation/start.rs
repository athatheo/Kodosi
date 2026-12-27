//! What happens before the runtime has a new session: its folder, its branch, its terminal, and the
//! line that starts in it.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio::sync::{mpsc, watch};
use tokio_util::task::TaskTracker;
use uuid::Uuid;

use crate::{
    Command, Config, Error, Result,
    agents::{self, Agent, AgentStart, Launch, Launcher, RunningAgent},
    canvas::{CanvasHandle, CanvasServices},
    chat::SessionChat,
    protocol::StartSize,
    provider::{self, ConversationIdentity},
    runtime::computer::{
        local::{StartedSession, canvas_folder},
        restore,
    },
    terminal::{Enter, NewSession, SessionChange, TerminalLook, TerminalSession},
    worktree,
};

/// A session on its way: what the person asked for, and what this computer gives it.
pub(super) struct Start {
    pub(super) id: Uuid,
    pub(super) command: Command,
    /// The agent of the session that it has to be like.
    pub(super) like: Option<RunningAgent>,
    pub(super) restored: Restored,
    pub(super) files: PathBuf,
    pub(super) chat: SessionChat,
    pub(super) look: watch::Receiver<TerminalLook>,
    pub(super) changes: mpsc::Sender<SessionChange>,
    pub(super) config: Config,
    pub(super) launcher: Arc<Launcher>,
    pub(super) services: CanvasServices,
    pub(super) cleanup: TaskTracker,
}

/// What a session that comes back brings along.
#[derive(Default)]
pub(in crate::runtime::computer) struct Restored {
    pub(in crate::runtime::computer) files: Option<Uuid>,
    pub(in crate::runtime::computer) screen: Option<PathBuf>,
    pub(in crate::runtime::computer) chat: Option<Agent>,
    /// Its folder is not there, so its agent does not start by itself.
    pub(in crate::runtime::computer) elsewhere: bool,
}

impl Start {
    /// Opens the terminal, and starts in it what the person asked for.
    pub(super) async fn run(self) -> Result<StartedSession> {
        let Self {
            id,
            command,
            like,
            restored,
            files,
            chat,
            look,
            changes,
            config,
            launcher,
            services,
            cleanup,
        } = self;
        let Command::CreateSession {
            name,
            working_dir,
            resume,
            branch,
            worktrees,
            command: line,
            agent,
            prompt,
            size,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected session creation".to_owned()));
        };
        let grid = size
            .map(StartSize::geometry)
            .transpose()?
            .unwrap_or_default();
        let folder = start_folder(&config, working_dir.as_deref(), worktrees.as_deref()).await?;
        let its_chat = chat.handle.clone();

        // The agent's line and the terminal both take their time, and neither needs the other.
        let line = async {
            match &resume {
                Some(saved) => resumed(&launcher, &folder, saved).await.map(Some),
                None => first_line(&launcher, like, agent, line, &name, prompt.as_deref()).await,
            }
        };
        let opened = Box::pin(async {
            let worktree = match &branch {
                Some(branch) => {
                    let place = worktrees.as_deref().map(Path::new);
                    Some(worktree::create(&folder, branch, place).await?)
                }
                None => None,
            };
            // From here on one owner handles failed launch, cancellation and a late result.
            let mut started = StartedSession {
                cleanup,
                terminal: None,
                opens_chat: false,
                elsewhere: restored.elsewhere,
                directory: worktree.as_ref().map_or(&folder, |tree| &tree.path).clone(),
                worktree,
            };
            let new = NewSession {
                id,
                program: shell(&config),
                arguments: Vec::new(),
                directory: started.directory.clone(),
                prompt_marks: Some(config.data_root.join("shell")),
                notes: Some(agents::notes_folder(&config.data_root)),
                screen: restore::earlier_screen(restored.screen).await,
                grid,
                canvas: CanvasHandle::spawn(id, &canvas_folder(&files), services),
                chat,
                look,
                files,
                changes,
            };
            started.terminal = Some(TerminalSession::spawn(new).await?);
            Ok::<_, Error>(started)
        });
        let (line, opened) = tokio::join!(line, opened);
        let (mut started, line) = (opened?, line?);

        let opens_in = line.as_ref().and_then(|line| line.opens_in);
        if let Some(agent) = opens_in.or(restored.chat) {
            its_chat.opens_in(Some(agent)).await;
            started.opens_chat = true;
        }
        if let Some(line) = line {
            // The session is there at once. What the line needs can take its time.
            let terminal = started.terminal.clone().ok_or(Error::Stopped)?;
            let folder = Some(started.directory.clone());
            let enter = if started.elsewhere {
                Enter::Person
            } else {
                Enter::Prepared
            };
            terminal.start(line.line.clone(), enter)?;
            tokio::spawn(async move {
                launcher.prepare(&line, folder).await;
                drop(terminal.start_is_prepared());
            });
        }
        Ok(started)
    }
}

/// What starts in the terminal, if anything does: an agent like another one, an agent, or a line of
/// the person's own.
async fn first_line(
    launcher: &Arc<Launcher>,
    like: Option<RunningAgent>,
    agent: Option<AgentStart>,
    line: Option<String>,
    name: &str,
    prompt: Option<&str>,
) -> Result<Option<Launch>> {
    let agent = match like {
        Some(running) => Some(launcher.start_like(running).await),
        None => agent,
    };
    Ok(match (agent, line) {
        (Some(agent), _) => {
            let line = launcher.line(&agent, name, prompt).await;
            Some(line.map_err(Error::Invalid)?)
        }
        (None, Some(line)) => Some(launcher.own_line(&line, prompt)),
        (None, None) => None,
    })
}

/// The agent of a saved conversation, which goes on with it in the folder of the conversation.
async fn resumed(
    launcher: &Launcher,
    folder: &Path,
    saved: &ConversationIdentity,
) -> Result<Launch> {
    let (provider, id) = (saved.provider, &saved.native_conversation_id);
    provider::validate_resume(launcher, provider, folder, id).await?;
    launcher.line_on(provider.agent(), id).await
}

pub(in crate::runtime::computer) fn shell(config: &Config) -> PathBuf {
    config
        .initial_shell
        .as_ref()
        .map_or_else(kodosi_os::process::default_shell, PathBuf::from)
}

async fn start_folder(
    config: &Config,
    working_dir: Option<&str>,
    worktrees: Option<&str>,
) -> Result<PathBuf> {
    let directory = working_dir.map_or_else(|| config.home.clone(), PathBuf::from);
    if !directory.is_absolute() || worktrees.is_some_and(|place| !Path::new(place).is_absolute()) {
        return Err(Error::Refused(text!(
            "Choose a folder by its full path on that computer."
        )));
    }
    let shown = directory.display().to_string();
    let missing = || Error::Refused(text!("There is no folder {folder}.", folder = &shown));
    let directory = tokio::task::spawn_blocking(move || kodosi_os::fs::canonicalize(&directory))
        .await
        .map_err(std::io::Error::from)?
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => missing(),
            _ => Error::Io(error),
        })?;
    if tokio::fs::metadata(&directory).await?.is_dir() {
        Ok(directory)
    } else {
        Err(missing())
    }
}
