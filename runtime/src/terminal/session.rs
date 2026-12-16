use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use kodosi_pty::{KodosiPty, PtyReader, ShutdownStage, Transfer, WaitOutcome};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::context::{Contexts, LocalMachine, TerminalContext};
use super::emulator::{SessionTerminalHandle, TerminalEffect};
use super::status::ProgramStatusRecords;
use super::subscribers::{MAX_RAW_BYTES, Subscribers};
use super::title::titles_look_same;
use super::{
    AgentRuns, BlockedKind, CellPixels, ChatAgent, ControlFrame, DataFrame, NO_AGENT, ProgramState,
    SessionChange, Subscription, TYPING, TerminalFace, TerminalLook, TerminalPixelGeometry,
    TerminalSize, agent_asks, someone_typing,
};
use super::{Paste, SentFile};
use crate::{
    Error, Result,
    canvas::{Canvas, CanvasHandle, CanvasView},
    chat::{ChatHandle, SessionChat},
    network::{CheckpointCut, FileUse, HostFile, HostRequest, PublishedFrame, TerminalControl},
    text::Text,
};

const COMMAND_CAPACITY: usize = 64;
const MAX_PENDING_BYTES: usize = 4 * 1024 * 1024;
const READ_BYTES: usize = MAX_RAW_BYTES;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
const START_PATIENCE: Duration = Duration::from_secs(3);
const START_LIMIT: Duration = Duration::from_secs(15);
/// Windows shells show no sign of reading keys, so a typed line can wait behind a slow profile.
const LINE_STARTS_WITHIN: Duration = if kodosi_pty::CONSOLE_HOST {
    Duration::from_secs(15)
} else {
    Duration::from_secs(2)
};
const PROMPT_QUIET: Duration = Duration::from_millis(300);
const PROGRAM_STARTS: Duration = Duration::from_millis(200);
const BUSY_UPKEEP: Duration = Duration::from_millis(20);
const IDLE_UPKEEP: Duration = Duration::from_millis(250);

type Completion = Option<std::result::Result<(), Text>>;

fn size_not_applied() -> Text {
    text!("The terminal could not apply its new size.")
}

enum InputKind {
    Keys,
    Message,
    Prompt(crate::agents::Agent),
}

enum Request {
    Subscribe(oneshot::Sender<Result<Subscription>>),
    Checkpoint {
        connection: Uuid,
        reply: oneshot::Sender<Result<CheckpointCut>>,
    },
    Unsubscribe(Uuid),
    Input {
        connection: Uuid,
        write: PendingWrite,
    },
    Paste {
        paste: Paste,
        reply: oneshot::Sender<Result<()>>,
    },
    Send {
        write: PendingWrite,
        kind: InputKind,
    },
    AwaitResume(tokio_util::sync::DropGuard),
    Resume(PendingWrite),
    Read {
        history: bool,
        reply: oneshot::Sender<Result<String>>,
    },
    PrimaryHistory(oneshot::Sender<Result<Vec<u8>>>),
    Resize {
        connection: Uuid,
        size: TerminalSize,
        geometry: Option<TerminalPixelGeometry>,
        claim: bool,
        reply: oneshot::Sender<Result<()>>,
    },
    Focus {
        connection: Uuid,
        focused: bool,
        returning: bool,
        reply: oneshot::Sender<Result<()>>,
    },
    Interrupt(oneshot::Sender<Result<()>>),
    Run {
        command: String,
        reply: oneshot::Sender<Result<()>>,
    },
    Start(String),
    Foreground {
        variable: &'static str,
        reply: oneshot::Sender<Result<Foreground>>,
    },
    Account {
        group: Option<u32>,
        account: Option<u8>,
    },
    Settings {
        group: Option<u32>,
        settings: crate::agents::AgentSettings,
    },
    Pending(Option<crate::agents::AgentSettings>),
    OfferContinue,
    Changes(Option<crate::worktree::WorktreeChanges>),
}

#[derive(Debug, Default)]
struct RunningAgent {
    settings: Option<crate::agents::AgentSettings>,
    pending: Option<crate::agents::AgentSettings>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Foreground {
    pub group: Option<u32>,
    pub variable: Option<String>,
    pub arguments: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct TerminalSession {
    pub incarnation_id: Uuid,
    pub(crate) process: Option<kodosi_os::process::Identity>,
    pub canvas: CanvasHandle,
    pub chat: ChatHandle,
    commands: mpsc::Sender<Request>,
    pub host_requests: mpsc::Sender<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    cancellation: CancellationToken,
    completion: watch::Receiver<Completion>,
    input_budget: Arc<Semaphore>,
}

impl TerminalSession {
    pub(crate) async fn spawn(
        id: Uuid,
        incarnation_id: Uuid,
        program: PathBuf,
        arguments: Vec<String>,
        directory: PathBuf,
        prompt_marks: Option<PathBuf>,
        notes: Option<PathBuf>,
        screen: Vec<u8>,
        (size, cell): (TerminalSize, CellPixels),
        canvas: CanvasHandle,
        chat: SessionChat,
        host_look: watch::Receiver<TerminalLook>,
        files: PathBuf,
        changes: mpsc::Sender<SessionChange>,
    ) -> Result<Self> {
        let clear_line = clear_line_keys(&program);
        let shell = crate::agents::shell_name(&program);
        let launch_directory = directory.clone();
        canvas.moved_to(directory.clone());
        let SessionChat {
            handle: chat,
            variables: chat_variables,
        } = chat;
        let look = *host_look.borrow();
        let (emulator, pty, reader) = tokio::task::spawn_blocking(move || -> Result<_> {
            let cwd = directory
                .to_str()
                .ok_or_else(|| Error::Invalid("working directory must be UTF-8".to_owned()))?;
            let emulator = SessionTerminalHandle::spawn(size, screen, look)?;
            let variables = kodosi_variables(id, notes.as_deref(), chat_variables);
            let environment = variables
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect::<Vec<_>>();
            let (pty, reader) = KodosiPty::spawn_program(
                &program,
                &arguments,
                Some(cwd),
                size.rows(),
                size.cols(),
                &environment,
                prompt_marks.as_deref(),
            )?;
            if let (Some(width), Some(height)) = cell.pty_pixels(size) {
                pty.resize(size.rows(), size.cols(), Some(width), Some(height))?;
            }
            Ok((emulator, pty, reader))
        })
        .await
        .map_err(|error| Error::Other(format!("Terminal startup failed: {error}")))??;
        #[cfg(unix)]
        chat.runs_in(pty.child_pid()).await;
        let (commands, receiver) = mpsc::channel(COMMAND_CAPACITY);
        let (host_requests, host_receiver) = mpsc::channel(COMMAND_CAPACITY);
        let (output, _) = broadcast::channel(256);
        let cancellation = CancellationToken::new();
        let (completed, completion) = watch::channel(None);
        let input_budget = Arc::new(Semaphore::new(MAX_PENDING_BYTES));
        let canvas_state = canvas.state();
        let screen_available = canvas.screen_availability();
        let session = Self {
            incarnation_id,
            process: kodosi_os::process::Identity::of(pty.child_pid()),
            canvas: canvas.clone(),
            chat: chat.clone(),
            commands,
            host_requests,
            output: output.clone(),
            cancellation: cancellation.clone(),
            completion,
            input_budget: Arc::clone(&input_budget),
        };
        let actor = LocalActor {
            id,
            incarnation: incarnation_id,
            pty,
            reader,
            emulator,
            commands: receiver,
            host: host_receiver,
            output,
            changes,
            cancellation,
            completed,
            input_budget,
            subscribers: Subscribers::default(),
            queue: VecDeque::new(),
            focused: HashMap::new(),
            resize_owner: None,
            requested: HashMap::new(),
            typed_at: None,
            resume: None,
            size,
            cell,
            sequence: 0,
            host_stop_reply: None,
            program: None,
            account: None,
            agent: RunningAgent::default(),
            clear_line,
            shell,
            start: None,
            typed_line: None,
            output_at: None,
            prompt: false,
            viewers: crate::canvas::Viewers::of(canvas.clone()),
            local_view: false,
            repository_directory: crate::worktree::main_repository(&launch_directory),
            working_directory: launch_directory,
            observed_directory: None,
            title: None,
            published_title: None,
            status: ProgramStatusRecords::default(),
            status_program: None,
            published_status: None,
            contexts: Contexts::default(),
            published_context: None,
            canvas,
            canvas_state,
            canvas_due: false,
            published_canvas: CanvasView::default(),
            screen_available,
            chat_linked: chat.linked(),
            published_chat: (None, 0, None),
            chat,
            host_look,
            look,
            files,
            saving: JoinSet::new(),
            stopped: false,
            rested: false,
            branch_changes: None,
            metadata_dirty: false,
            next_program_check: tokio::time::Instant::now() + Duration::from_secs(1),
            next_refresh: tokio::time::Instant::now(),
        };
        tokio::spawn(actor.run());
        Ok(session)
    }

    pub(crate) fn output(&self) -> broadcast::Receiver<PublishedFrame> {
        self.output.subscribe()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.cancellation.is_cancelled() || self.commands.is_closed()
    }

    pub(crate) fn subscribe(&self) -> impl Future<Output = Result<Subscription>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(self.send(Request::Subscribe(reply)), response)
    }

    pub(crate) fn checkpoint(
        &self,
        connection: Uuid,
    ) -> impl Future<Output = Result<CheckpointCut>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(
            self.send(Request::Checkpoint { connection, reply }),
            response,
        )
    }

    pub(crate) fn unsubscribe(&self, connection: Uuid) {
        drop(self.send(Request::Unsubscribe(connection)));
    }

    #[cfg(all(test, unix))]
    pub(crate) fn input(&self, connection: Uuid, bytes: Bytes) -> Result<()> {
        let write = PendingWrite::new(bytes, &self.input_budget, None)?;
        self.send(Request::Input { connection, write })
    }

    pub(crate) fn write_input(
        &self,
        connection: Uuid,
        bytes: Bytes,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        self.write_for(bytes, None, move |write| Request::Input {
            connection,
            write,
        })
    }

    fn write_for<F: FnOnce(PendingWrite) -> Request>(
        &self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
        command: F,
    ) -> impl Future<Output = Result<()>> + Send + use<F> {
        let (reply, response) = oneshot::channel();
        let admission =
            PendingWrite::new(bytes, &self.input_budget, authorization).and_then(|mut write| {
                write.completion = Some(InputCompletion::Local(reply));
                self.send(command(write))
            });
        await_reply(admission, response)
    }

    pub(crate) fn paste(&self, paste: Paste) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(self.send(Request::Paste { paste, reply }), response)
    }

    pub(crate) fn send_input(
        &self,
        bytes: Bytes,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        self.write_for(bytes, None, |write| Request::Send {
            write,
            kind: InputKind::Keys,
        })
    }

    pub(crate) fn message(&self, bytes: Bytes) -> impl Future<Output = Result<()>> + Send + use<> {
        self.write_for(bytes, None, |write| Request::Send {
            write,
            kind: InputKind::Message,
        })
    }

    pub(crate) fn prompt(
        &self,
        bytes: Bytes,
        agent: crate::agents::Agent,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        self.write_for(bytes, None, move |write| Request::Send {
            write,
            kind: InputKind::Prompt(agent),
        })
    }

    pub(crate) fn await_resume(&self) -> Result<CancellationToken> {
        let token = CancellationToken::new();
        self.chat.await_resume(token.clone().drop_guard())?;
        self.send(Request::AwaitResume(token.clone().drop_guard()))?;
        Ok(token)
    }

    pub(crate) fn resume_input(
        &self,
        bytes: Bytes,
        token: CancellationToken,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        self.write_for(bytes, Some(token), Request::Resume)
    }

    pub(crate) fn read(
        &self,
        history: bool,
    ) -> impl Future<Output = Result<String>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(self.send(Request::Read { history, reply }), response)
    }

    pub(crate) fn primary_history(&self) -> impl Future<Output = Result<Vec<u8>>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(self.send(Request::PrimaryHistory(reply)), response)
    }

    pub(crate) fn resize(
        &self,
        connection: Uuid,
        size: TerminalSize,
        geometry: Option<TerminalPixelGeometry>,
        claim: bool,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        let admission = validate_pixels(size, geometry).and_then(|()| {
            self.send(Request::Resize {
                connection,
                size,
                geometry,
                claim,
                reply,
            })
        });
        await_reply(admission, response)
    }

    pub(crate) fn focus(
        &self,
        connection: Uuid,
        focused: bool,
        returning: bool,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(
            self.send(Request::Focus {
                connection,
                focused,
                returning,
                reply,
            }),
            response,
        )
    }

    pub(crate) fn interrupt(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(self.send(Request::Interrupt(reply)), response)
    }

    pub(crate) fn run(&self, command: String) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(self.send(Request::Run { command, reply }), response)
    }

    pub(crate) fn start(&self, command: String) -> Result<()> {
        self.send(Request::Start(command))
    }

    pub(crate) fn set_account(&self, group: Option<u32>, account: Option<u8>) -> Result<()> {
        self.send(Request::Account { group, account })
    }

    pub(crate) fn set_settings(
        &self,
        group: Option<u32>,
        settings: crate::agents::AgentSettings,
    ) -> Result<()> {
        self.send(Request::Settings { group, settings })
    }

    pub(crate) fn set_pending(&self, pending: Option<crate::agents::AgentSettings>) -> Result<()> {
        self.send(Request::Pending(pending))
    }

    pub(crate) fn offer_continue(&self) -> Result<()> {
        self.send(Request::OfferContinue)
    }

    pub(crate) fn set_changes(
        &self,
        changes: Option<crate::worktree::WorktreeChanges>,
    ) -> Result<()> {
        self.send(Request::Changes(changes))
    }

    pub(crate) fn foreground(
        &self,
        variable: &'static str,
    ) -> impl Future<Output = Result<Foreground>> + Send + use<> {
        let (reply, response) = oneshot::channel();
        await_reply(self.send(Request::Foreground { variable, reply }), response)
    }

    pub(crate) fn close(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        self.cancellation.cancel();
        let mut completion = self.completion.clone();
        async move {
            tokio::time::timeout(STOP_TIMEOUT, async {
                loop {
                    let result = completion.borrow_and_update().clone();
                    if let Some(result) = result {
                        return result.map_err(Error::Text);
                    }
                    completion.changed().await.map_err(|_| {
                        Error::Other("Terminal shutdown was not confirmed.".to_owned())
                    })?;
                }
            })
            .await
            .map_err(|_| Error::Other("Terminal shutdown was not confirmed in time.".to_owned()))?
        }
    }

    pub(crate) fn cancel(&self) {
        self.cancellation.cancel();
    }

    fn send(&self, command: Request) -> Result<()> {
        if self.is_closed() {
            return Err(Error::Stopped);
        }
        self.commands
            .try_send(command)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Stopped,
            })
    }
}

async fn await_reply<T>(
    admission: Result<()>,
    response: oneshot::Receiver<Result<T>>,
) -> Result<T> {
    admission?;
    tokio::time::timeout(REQUEST_TIMEOUT, response)
        .await
        .map_err(|_| Error::Other("terminal request timed out".to_owned()))?
        .map_err(|_| Error::Stopped)?
}

enum InputCompletion {
    Local(oneshot::Sender<Result<()>>),
    Remote(oneshot::Sender<std::result::Result<serde_json::Value, Text>>),
}

impl InputCompletion {
    fn send(self, result: Result<()>) {
        match self {
            Self::Local(reply) => drop(reply.send(result)),
            Self::Remote(reply) => drop(
                reply.send(
                    result
                        .map(|()| serde_json::json!({"accepted": true}))
                        .map_err(|error| error.text()),
                ),
            ),
        }
    }
}

struct PendingWrite {
    bytes: Bytes,
    offset: usize,
    authorization: Option<CancellationToken>,
    completion: Option<InputCompletion>,
    budget: OwnedSemaphorePermit,
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        if let Some(completion) = self.completion.take() {
            completion.send(Err(Error::Other(
                "Input delivery was interrupted; do not retry automatically.".to_owned(),
            )));
        }
    }
}

impl PendingWrite {
    fn reserve(budget: &Arc<Semaphore>, size: usize, held: usize) -> Result<OwnedSemaphorePermit> {
        if size > super::TERMINAL_INPUT_MAX_BYTES {
            return Err(Error::Invalid("terminal input exceeds 1 MiB".to_owned()));
        }
        let count = u32::try_from(size - held).map_err(|_| Error::Busy)?;
        Arc::clone(budget)
            .try_acquire_many_owned(count)
            .map_err(|_| Error::Busy)
    }

    fn new(
        bytes: Bytes,
        budget: &Arc<Semaphore>,
        authorization: Option<CancellationToken>,
    ) -> Result<Self> {
        Ok(Self {
            budget: Self::reserve(budget, bytes.len(), 0)?,
            bytes,
            offset: 0,
            authorization,
            completion: None,
        })
    }

    fn is_cancelled(&self) -> bool {
        self.authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    }

    fn complete(&mut self) {
        if let Some(completion) = self.completion.take() {
            completion.send(Ok(()));
        }
    }
}

struct StartLine {
    line: String,
    since: tokio::time::Instant,
    early: VecDeque<PendingWrite>,
}

struct TypedLine {
    at: tokio::time::Instant,
    shell_waited: bool,
}

impl TypedLine {
    fn now() -> Self {
        Self {
            at: tokio::time::Instant::now(),
            shell_waited: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Controller {
    Local(Uuid),
    Remote(Uuid),
}

struct ResizeOwner {
    controller: Controller,
    authorization: CancellationToken,
}

#[derive(Clone, Copy)]
struct RequestedSize {
    size: TerminalSize,
    geometry: Option<TerminalPixelGeometry>,
    taken_turn: u64,
}

enum ResizeError {
    Rejected(Error),
    Diverged(Error),
}

impl ResizeError {
    fn split(self) -> (Error, bool) {
        match self {
            Self::Rejected(error) => (error, false),
            Self::Diverged(error) => (error, true),
        }
    }
}

fn validate_pixels(size: TerminalSize, geometry: Option<TerminalPixelGeometry>) -> Result<()> {
    let Some(geometry) = geometry else {
        return Ok(());
    };
    let geometry = geometry
        .validate_for_size(size)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    u16::try_from(geometry.width_pixels())
        .map_err(|_| Error::Invalid("terminal pixel width exceeds the PTY limit".to_owned()))?;
    u16::try_from(geometry.height_pixels())
        .map_err(|_| Error::Invalid("terminal pixel height exceeds the PTY limit".to_owned()))?;
    Ok(())
}

fn session_path() -> Option<String> {
    let inherited = std::env::var_os("PATH").filter(|path| !path.is_empty())?;
    if cfg!(windows) {
        return None;
    }
    let with_command = std::env::current_exe()
        .ok()
        .and_then(|program| path_with_command(&inherited, program.parent()?));
    let listed = with_command
        .as_deref()
        .map_or(inherited.as_os_str(), std::ffi::OsStr::new);
    kodosi_os::fs::home_dir()
        .ok()
        .and_then(|home| crate::agents::path_with_installed_agents(listed, &home))
        .and_then(|path| path.into_string().ok())
        .or(with_command)
}

fn kodosi_variables(
    id: Uuid,
    notes: Option<&Path>,
    chat: Vec<(&'static str, String)>,
) -> Vec<(&'static str, String)> {
    let mut variables = vec![
        ("KODOSI_SESSION_ID", id.to_string()),
        ("KODOSI_VERSION", crate::PRODUCT_VERSION.to_owned()),
        (
            crate::agents::CONTEXT_VARIABLE,
            crate::agents::CONTEXT.trim().to_owned(),
        ),
    ];
    variables.extend(chat);
    variables.extend(session_path().map(|path| ("PATH", path)));
    if let Some(notes) = notes {
        variables.extend(
            copilot_notes(notes).map(|folders| (crate::agents::COPILOT_INSTRUCTIONS, folders)),
        );
        variables.extend(
            crate::agents::plugin_dirs(notes)
                .map(|folders| (crate::agents::CLAUDE_PLUGINS, folders)),
        );
        variables.extend(
            crate::agents::skill_dirs(notes)
                .map(|folders| (crate::agents::COPILOT_SKILLS, folders)),
        );
    }
    variables
}

fn copilot_notes(folder: &Path) -> Option<String> {
    let folder = folder.to_str()?;
    Some(
        std::env::var(crate::agents::COPILOT_INSTRUCTIONS)
            .ok()
            .filter(|folders| !folders.is_empty())
            .map_or_else(
                || folder.to_owned(),
                |folders| format!("{folders},{folder}"),
            ),
    )
}

fn path_with_command(path: &std::ffi::OsStr, folder: &Path) -> Option<String> {
    if !folder.join("kodosi").is_file() {
        return None;
    }
    let others = std::env::split_paths(path).filter(|other| other.as_path() != folder);
    std::env::join_paths(std::iter::once(folder.to_path_buf()).chain(others))
        .ok()?
        .into_string()
        .ok()
}

fn clear_line_keys(shell: &Path) -> &'static str {
    let stem = shell
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    if ["pwsh", "powershell", "cmd"]
        .iter()
        .any(|windows| windows.eq_ignore_ascii_case(stem))
    {
        "\x03"
    } else {
        "\x05\x15"
    }
}

struct LocalActor {
    id: Uuid,
    incarnation: Uuid,
    pty: KodosiPty,
    reader: PtyReader,
    emulator: SessionTerminalHandle,
    commands: mpsc::Receiver<Request>,
    host: mpsc::Receiver<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    changes: mpsc::Sender<SessionChange>,
    cancellation: CancellationToken,
    completed: watch::Sender<Completion>,
    input_budget: Arc<Semaphore>,
    subscribers: Subscribers,
    queue: VecDeque<PendingWrite>,
    focused: HashMap<Controller, CancellationToken>,
    resize_owner: Option<ResizeOwner>,
    requested: HashMap<Controller, RequestedSize>,
    typed_at: Option<tokio::time::Instant>,
    // Only armed during a restored agent's startup. Taking it also cancels
    // any queued continuation, including Enter after the paste delay.
    resume: Option<tokio_util::sync::DropGuard>,
    size: TerminalSize,
    cell: CellPixels,
    sequence: u64,
    host_stop_reply: Option<oneshot::Sender<std::result::Result<serde_json::Value, Text>>>,
    program: Option<String>,
    account: Option<u8>,
    agent: RunningAgent,
    clear_line: &'static str,
    shell: String,
    start: Option<StartLine>,
    typed_line: Option<TypedLine>,
    output_at: Option<tokio::time::Instant>,
    prompt: bool,
    viewers: crate::canvas::Viewers,
    local_view: bool,
    working_directory: PathBuf,
    repository_directory: Option<PathBuf>,
    observed_directory: Option<PathBuf>,
    title: Option<String>,
    published_title: Option<String>,
    status: ProgramStatusRecords,
    status_program: Option<u32>,
    published_status: Option<super::ProgramStatus>,
    contexts: Contexts,
    published_context: Option<TerminalContext>,
    canvas: CanvasHandle,
    canvas_state: watch::Receiver<Canvas>,
    canvas_due: bool,
    published_canvas: CanvasView,
    screen_available: watch::Receiver<bool>,
    chat: ChatHandle,
    chat_linked: watch::Receiver<Option<ChatAgent>>,
    published_chat: (Option<TerminalFace>, u8, Option<AgentRuns>),
    host_look: watch::Receiver<TerminalLook>,
    look: TerminalLook,
    files: PathBuf,
    saving: JoinSet<SavedFile>,
    stopped: bool,
    rested: bool,
    branch_changes: Option<crate::worktree::WorktreeChanges>,
    metadata_dirty: bool,
    next_program_check: tokio::time::Instant,
    next_refresh: tokio::time::Instant,
}

struct SavedFile {
    authorization: Option<CancellationToken>,
    path: Result<Option<PathBuf>>,
    following: bool,
    completion: InputCompletion,
}

impl LocalActor {
    fn connected_users(&self) -> Vec<String> {
        self.viewers
            .users()
            .chain(self.viewers.owner().filter(|_| self.local_view))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .take(crate::protocol::TERMINAL_VIEWERS_MOST)
            .collect()
    }

    fn note_local_view(&mut self) {
        let showing = self.subscribers.has_active();
        if showing != self.local_view {
            self.local_view = showing;
            if self.viewers.owner().is_some() {
                self.publish_presence();
            }
        }
    }

    fn publish_presence(&mut self) {
        self.metadata_dirty = true;
        drop(self.changes.try_send(SessionChange::Presence {
            id: self.id,
            users: self.connected_users(),
        }));
    }

    fn metadata(&self) -> super::TerminalMetadata {
        super::TerminalMetadata {
            connected_users: self.connected_users(),
            directory: Some(self.working_directory.to_string_lossy().into_owned()),
            repository_dir: self
                .repository_directory
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .filter(|folder| super::is_valid_folder(folder)),
            title: self
                .title
                .as_ref()
                .map(|title| title.chars().take(1024).collect()),
            program: self.live_program(),
            account: self.account,
            settings: self.agent.settings.clone().map(Box::new),
            pending: self.agent.pending.clone().map(Box::new),
            status: self.status.summary(),
            context: self.published_context.clone(),
            canvas: self.canvas.current().map(Box::new),
            screen_available: *self.screen_available.borrow(),
            face: self.face(),
            helpers: self.helpers(),
            look: self.look,
            stopped: self.stopped,
            changes: self.branch_changes,
        }
    }

    fn forget_stop_when_working(&mut self) {
        match self.status.summary().map(|status| status.state) {
            Some(ProgramState::Working) if self.rested => self.set_stopped(false),
            Some(ProgramState::Idle | ProgramState::Done | ProgramState::Blocked) => {
                self.rested = true;
            }
            _ => {}
        }
    }

    fn set_stopped(&mut self, stopped: bool) {
        if self.stopped != stopped
            && self
                .changes
                .try_send(SessionChange::Stopped {
                    id: self.id,
                    stopped,
                })
                .is_ok()
        {
            self.stopped = stopped;
            self.metadata_dirty = true;
        }
    }

    async fn follow_look(&mut self) {
        let look = *self.host_look.borrow();
        if look == self.look {
            return;
        }
        match self.emulator.change_look(look).await {
            Ok(report) => {
                self.look = look;
                self.metadata_dirty = true;
                if let Err(error) = self.enqueue(Bytes::from(report), None) {
                    tracing::warn!(id = %self.id, %error, "the program did not hear the new look");
                }
            }
            Err(error) => {
                tracing::debug!(id = %self.id, %error, "the terminal takes its new look at a later upkeep");
            }
        }
    }

    fn face(&self) -> Option<TerminalFace> {
        let face = self.chat_linked.borrow().as_ref()?.face;
        let signs_in = face == TerminalFace::Chat
            && self
                .status
                .summary()
                .is_some_and(|status| status.kind == Some(BlockedKind::Auth));
        Some(if signs_in {
            TerminalFace::Terminal
        } else {
            face
        })
    }

    fn helpers(&self) -> u8 {
        self.chat_linked
            .borrow()
            .as_ref()
            .map_or(0, |agent| agent.helpers)
    }

    fn publish_chat(&mut self) {
        let (face, helpers) = (self.face(), self.helpers());
        let (published_face, published_helpers, published_runs) = &self.published_chat;
        let same_runs = self
            .chat_linked
            .borrow()
            .as_ref()
            .and_then(|agent| agent.runs.as_ref())
            == published_runs.as_ref();
        if same_runs && (face, helpers) == (*published_face, *published_helpers) {
            return;
        }
        let runs = self
            .chat_linked
            .borrow()
            .as_ref()
            .and_then(|agent| agent.runs.clone());
        self.metadata_dirty = true;
        if self
            .changes
            .try_send(SessionChange::Chat {
                id: self.id,
                face,
                helpers,
                runs: runs.clone(),
            })
            .is_ok()
        {
            self.published_chat = (face, helpers, runs);
        }
    }

    fn publish_canvas(&mut self) {
        if !self.canvas_due && !self.canvas_state.has_changed().unwrap_or(false) {
            return;
        }
        self.published_canvas = self.canvas_state.borrow_and_update().view();
        self.metadata_dirty = true;
        self.canvas_due = self
            .changes
            .try_send(SessionChange::Canvas { id: self.id })
            .is_err();
    }

    fn publish_metadata(&mut self) {
        if self.metadata_dirty {
            self.metadata_dirty = false;
            drop(self.output.send(PublishedFrame::Metadata(self.metadata())));
        }
    }

    fn publish_screen(&mut self) {
        if self.screen_available.has_changed().unwrap_or(false) {
            self.screen_available.mark_unchanged();
            self.metadata_dirty = true;
        }
    }

    fn publish_context(&mut self) {
        let context = self.contexts.summary(LocalMachine::get());
        if context != self.published_context
            && self
                .changes
                .try_send(SessionChange::Context {
                    id: self.id,
                    context: context.clone(),
                })
                .is_ok()
        {
            self.published_context = context;
            self.metadata_dirty = true;
        }
    }

    fn reports_wait(&self) -> bool {
        self.status_program
            .is_some_and(|program| self.pty.foreground_process_group() == Some(program))
            && self
                .status
                .summary()
                .is_some_and(|status| status.state.waiting(false).is_some())
    }

    fn publish_status(&mut self) {
        let status = self.status.summary();
        if status != self.published_status
            && self
                .changes
                .try_send(SessionChange::Status {
                    id: self.id,
                    status: status.clone(),
                })
                .is_ok()
        {
            self.published_status = status;
            self.metadata_dirty = true;
        }
    }

    fn metadata_checkpoint(&self, mut checkpoint: super::Checkpoint) -> super::Checkpoint {
        checkpoint.metadata = Some(Box::new(self.metadata()));
        checkpoint
    }

    fn enqueue(&mut self, bytes: Bytes, authorization: Option<CancellationToken>) -> Result<()> {
        self.queue
            .push_back(PendingWrite::new(bytes, &self.input_budget, authorization)?);
        Ok(())
    }

    fn drop_cancelled_input(&mut self) {
        let in_flight = self.reader.write_in_flight();
        let mut index = 0;
        self.queue.retain(|write| {
            let keep = (in_flight && index == 0) || !write.is_cancelled();
            index += 1;
            keep
        });
        if let Some(start) = &mut self.start {
            start.early.retain(|write| !write.is_cancelled());
        }
    }

    fn type_keys(&mut self, write: PendingWrite) {
        self.resume = None;
        self.typed_at = Some(tokio::time::Instant::now());
        self.set_stopped(false);
        match &mut self.start {
            Some(start) => start.early.push_back(write),
            None => self.queue.push_back(write),
        }
    }

    fn pending_input(&mut self) -> Option<Bytes> {
        let in_flight = self.reader.write_in_flight();
        while let Some(write) = self.queue.front_mut() {
            if in_flight {
                return Some(write.bytes.slice(write.offset..));
            }
            if write.is_cancelled() {
                self.queue.pop_front();
            } else if write.offset == write.bytes.len() {
                write.complete();
                self.queue.pop_front();
            } else {
                return Some(write.bytes.slice(write.offset..));
            }
        }
        None
    }

    fn wrote(&mut self, count: usize) {
        if let Some(write) = self.queue.front_mut() {
            write.offset = (write.offset + count).min(write.bytes.len());
            if write.offset == write.bytes.len() {
                write.complete();
                self.queue.pop_front();
            }
        }
    }

    async fn apply_resize(
        &mut self,
        controller: Controller,
        authorization: CancellationToken,
        size: TerminalSize,
        geometry: Option<TerminalPixelGeometry>,
        claim: bool,
    ) -> std::result::Result<(), ResizeError> {
        validate_pixels(size, geometry).map_err(ResizeError::Rejected)?;
        let taken_turn = self
            .requested
            .get(&controller)
            .map_or(0, |requested| requested.taken_turn);
        self.requested.insert(
            controller,
            RequestedSize {
                size,
                geometry,
                taken_turn,
            },
        );
        let cell = geometry.map_or(self.cell, CellPixels::of);
        let (width, height) = cell.pty_pixels(size);
        if authorization.is_cancelled() {
            return Err(ResizeError::Rejected(Error::Stale));
        }
        if self.resize_owner.as_ref().is_some_and(|owner| {
            !owner.authorization.is_cancelled() && owner.controller != controller
        }) && !claim
        {
            return Err(ResizeError::Rejected(Error::Refused(text!(
                "Another terminal view controls the size. Focus this view to resize it."
            ))));
        }
        // A viewer can take sizing authority without changing the grid. Replaying
        // an identical resize can clear a shell prompt and wake every viewer.
        let changed = self.size != size || self.cell != cell;
        if changed {
            self.resize_grid(size, cell, width, height).await?;
        }
        let taken_turn = self
            .requested
            .values()
            .map(|requested| requested.taken_turn)
            .max()
            .map_or(1, |latest| latest + 1);
        self.requested.insert(
            controller,
            RequestedSize {
                size,
                geometry,
                taken_turn,
            },
        );
        self.resize_owner = Some(ResizeOwner {
            controller,
            authorization,
        });
        if changed {
            self.publish_size(size, cell);
        }
        Ok(())
    }

    async fn resize_grid(
        &mut self,
        size: TerminalSize,
        cell: CellPixels,
        width: Option<u16>,
        height: Option<u16>,
    ) -> std::result::Result<(), ResizeError> {
        self.pty
            .resize(size.rows(), size.cols(), width, height)
            .map_err(Error::from)
            .map_err(ResizeError::Rejected)?;
        // Ghostty's post-reflow prompt clear misses wrapped rows, so a taller screen clears it first.
        if size.cols() != self.size.cols()
            && self
                .emulator
                .cursor_at_prompt()
                .await
                .map_err(ResizeError::Diverged)?
            && let Ok(taller) = TerminalSize::new(self.size.rows() + 1, self.size.cols())
        {
            self.emulator
                .resize(taller.rows(), taller.cols(), cell)
                .await
                .map_err(ResizeError::Diverged)?;
            self.publish_size(taller, cell);
        }
        let effects = self
            .emulator
            .resize(size.rows(), size.cols(), cell)
            .await
            .map_err(ResizeError::Diverged)?;
        self.size = size;
        self.cell = cell;
        for bytes in effects {
            self.enqueue(Bytes::from(bytes), None)
                .map_err(ResizeError::Diverged)?;
        }
        Ok(())
    }

    fn publish_size(&mut self, size: TerminalSize, cell: CellPixels) {
        self.subscribers.control(&ControlFrame::Resize {
            rows: size.rows(),
            cols: size.cols(),
            cell,
            at_sequence: self.sequence,
        });
        drop(self.output.send(PublishedFrame::Resize {
            rows: size.rows(),
            cols: size.cols(),
            cell,
            at_sequence: self.sequence,
        }));
    }

    async fn set_focus(
        &mut self,
        controller: Controller,
        authorization: Option<CancellationToken>,
        focused: bool,
    ) -> Result<()> {
        if authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(Error::Stale);
        }
        let was_focused = !self.focused.is_empty();
        if let Some(authorization) = &authorization {
            if focused {
                self.focused.insert(controller, authorization.clone());
            } else {
                self.focused.remove(&controller);
            }
        } else {
            self.focused.remove(&controller);
        }
        let is_focused = !self.focused.is_empty();
        if was_focused != is_focused {
            let bytes = self.emulator.set_focused(is_focused).await?;
            self.enqueue(
                Bytes::from(bytes),
                if focused { authorization } else { None },
            )?;
        }
        Ok(())
    }

    async fn focus_view(
        &mut self,
        controller: Controller,
        authorization: CancellationToken,
        focused: bool,
        acted: bool,
    ) -> (Result<()>, bool) {
        if let Err(error) = self
            .set_focus(controller, Some(authorization.clone()), focused)
            .await
        {
            return (Err(error), false);
        }
        if !focused || !acted {
            return (Ok(()), false);
        }
        match self.acted(controller, authorization).await {
            Ok(()) => (Ok(()), false),
            Err(error) => (Err(error), true),
        }
    }

    async fn acted(
        &mut self,
        controller: Controller,
        authorization: CancellationToken,
    ) -> Result<()> {
        if self
            .resize_owner
            .as_ref()
            .is_some_and(|owner| owner.controller == controller)
        {
            return Ok(());
        }
        if self.requested.contains_key(&controller) {
            return self.take_requested_size(controller, authorization).await;
        }
        self.resize_owner = Some(ResizeOwner {
            controller,
            authorization,
        });
        Ok(())
    }

    async fn take_requested_size(
        &mut self,
        controller: Controller,
        authorization: CancellationToken,
    ) -> Result<()> {
        let Some(requested) = self.requested.get(&controller).copied() else {
            return Ok(());
        };
        match self
            .apply_resize(
                controller,
                authorization,
                requested.size,
                requested.geometry,
                true,
            )
            .await
        {
            Ok(()) => Ok(()),
            Err(ResizeError::Rejected(error)) => {
                tracing::debug!(id = %self.id, %error, "a focused view kept the terminal size");
                Ok(())
            }
            Err(ResizeError::Diverged(error)) => Err(error),
        }
    }

    async fn give_size_back(&mut self) -> Option<Text> {
        self.resize_owner = None;
        let (controller, authorization) = self
            .focused
            .iter()
            .filter(|(_, authorization)| !authorization.is_cancelled())
            .filter_map(|(controller, authorization)| {
                self.requested
                    .get(controller)
                    .map(|requested| (requested.taken_turn, *controller, authorization))
            })
            .max_by_key(|(turn, ..)| *turn)
            .map(|(_, controller, authorization)| (controller, authorization.clone()))?;
        let error = self
            .take_requested_size(controller, authorization)
            .await
            .err()?;
        tracing::warn!(id = %self.id, %error, "the terminal could not give the size back");
        Some(size_not_applied())
    }

    fn typing(&self) -> bool {
        self.typed_at.is_some_and(|at| at.elapsed() < TYPING)
    }

    async fn release(&mut self, controller: Controller) -> Option<Text> {
        self.requested.remove(&controller);
        if self.focused.contains_key(&controller)
            && let Err(error) = self.set_focus(controller, None, false).await
        {
            tracing::warn!(id = %self.id, %error, "terminal view release was incomplete");
        }
        if self
            .resize_owner
            .as_ref()
            .is_some_and(|owner| owner.controller == controller)
        {
            return self.give_size_back().await;
        }
        None
    }

    fn type_start_line(&mut self) {
        let Some(start) = &self.start else {
            return;
        };
        let waited = start.since.elapsed();
        let quiet = self
            .output_at
            .is_some_and(|output| output.elapsed() >= PROMPT_QUIET);
        let prompt = self.pty.foreground_is_child()
            && (self.pty.reads_keys()
                || (kodosi_pty::CONSOLE_HOST && quiet)
                || waited >= START_PATIENCE);
        if !prompt && waited < START_LIMIT {
            return;
        }
        let Some(StartLine { line, early, .. }) = self.start.take() else {
            return;
        };
        if !prompt {
            tracing::info!(id = %self.id, "the start line was dropped because the shell runs another program");
            self.line_ended();
        } else if let Err(error) = self.enqueue(Bytes::from(format!("{line}\r")), None) {
            tracing::warn!(id = %self.id, %error, "the start line was not typed");
            self.line_ended();
        } else {
            self.typed_line = Some(TypedLine::now());
            self.next_program_check = tokio::time::Instant::now() + PROGRAM_STARTS;
        }
        self.queue.extend(early);
    }

    fn line_ended(&mut self) {
        if self
            .changes
            .try_send(SessionChange::LineEnded { id: self.id })
            .is_err()
        {
            self.typed_line = Some(TypedLine::now());
        }
    }

    fn busy(&self) -> bool {
        self.start.is_some() || !self.queue.is_empty() || self.subscribers.behind()
    }

    async fn maintain(&mut self) -> Option<Text> {
        self.subscribers.prune();
        self.type_start_line();
        if self.subscribers.caught_up() && tokio::time::Instant::now() >= self.next_refresh {
            match self.emulator.checkpoint_data(true, u64::MAX).await {
                Ok(cut) => self
                    .subscribers
                    .refresh(&cut.checkpoint, cut.applied_sequence),
                Err(error) => {
                    tracing::warn!(id = %self.id, %error, "terminal view refresh failed; it will be tried again");
                    self.next_refresh = tokio::time::Instant::now() + Duration::from_secs(1);
                }
            }
        }
        if tokio::time::Instant::now() >= self.next_program_check {
            self.next_program_check = tokio::time::Instant::now() + Duration::from_secs(1);
            self.observe_foreground();
        }
        self.follow_look().await;
        self.publish_status();
        self.publish_context();
        self.publish_canvas();
        self.publish_screen();
        self.publish_chat();
        if !titles_look_same(self.title.as_deref(), self.published_title.as_deref())
            && self
                .changes
                .try_send(SessionChange::Title {
                    id: self.id,
                    title: self.title.clone(),
                })
                .is_ok()
        {
            self.published_title.clone_from(&self.title);
        }
        self.publish_metadata();
        let expired = self
            .focused
            .iter()
            .filter(|(_, token)| token.is_cancelled())
            .map(|(controller, _)| *controller)
            .collect::<Vec<_>>();
        for controller in expired {
            if let Some(reason) = self.release(controller).await {
                return Some(reason);
            }
        }
        if self
            .resize_owner
            .as_ref()
            .is_some_and(|owner| owner.authorization.is_cancelled())
            && let Some(reason) = self.give_size_back().await
        {
            return Some(reason);
        }
        self.drop_cancelled_input();
        None
    }

    fn observe_foreground(&mut self) {
        if let Some(path) = self.pty.working_directory()
            && self.observed_directory.as_ref() != Some(&path)
            && self.set_working_directory(path.clone())
        {
            self.observed_directory = Some(path);
        }
        let program = self.live_program();
        let prompt = self.at_prompt(program.as_deref());
        if program != self.program
            && self
                .changes
                .try_send(SessionChange::Program {
                    id: self.id,
                    program: program.clone(),
                })
                .is_ok()
        {
            if self
                .program
                .as_deref()
                .is_some_and(crate::agents::is_agent_name)
            {
                self.resume = None;
            }
            self.program = program;
            self.account = None;
            self.agent.settings = None;
            self.agent.pending = None;
            self.metadata_dirty = true;
        }
        if prompt != self.prompt
            && self
                .changes
                .try_send(SessionChange::Prompt {
                    id: self.id,
                    prompt,
                })
                .is_ok()
        {
            self.prompt = prompt;
        }
        let waits = prompt && (self.pty.reads_keys() || kodosi_pty::CONSOLE_HOST);
        if let Some(typed) = &mut self.typed_line {
            let ended = waits && typed.shell_waited && typed.at.elapsed() >= LINE_STARTS_WITHIN;
            typed.shell_waited = waits;
            if ended
                && self
                    .changes
                    .try_send(SessionChange::LineEnded { id: self.id })
                    .is_ok()
            {
                self.typed_line = None;
            }
        }
        if self.status_program.is_some()
            && self.pty.foreground_process_group() != self.status_program
        {
            self.status_program = None;
            self.status.program_exited();
            self.resume = None;
            self.set_stopped(false);
        }
        if self.pty.foreground_is_child()
            && let Some(shell) = self.pty.foreground_process_group()
        {
            self.contexts.shell_in_front(shell);
        }
    }

    async fn apply_output(&mut self, bytes: Bytes, accepting_input: bool) -> Result<()> {
        self.output_at = Some(tokio::time::Instant::now());
        let applied = self.emulator.process_output(bytes.clone()).await?;
        if applied.processing_failed
            || applied.applied_sequence != self.sequence.checked_add(1).ok_or(Error::Stopped)?
        {
            return Err(Error::Other(
                "terminal parser failed to apply output".to_owned(),
            ));
        }
        self.subscribers.data(&DataFrame {
            sequence: self.sequence,
            bytes: bytes.clone(),
        });
        drop(self.output.send(PublishedFrame::Raw {
            sequence: self.sequence,
            bytes,
        }));
        self.sequence = applied.applied_sequence;
        let mut writer: Option<Option<u32>> = None;
        for effect in applied.effects {
            match effect {
                TerminalEffect::PtyWrite(bytes) => {
                    if accepting_input && let Err(error) = self.enqueue(Bytes::from(bytes), None) {
                        tracing::warn!(id = %self.id, %error, "terminal reply dropped because the input queue is full");
                    }
                }
                TerminalEffect::Cwd(path) => {
                    self.set_working_directory(path);
                }
                TerminalEffect::Title(title) => {
                    let title = (!title.trim().is_empty()).then_some(title);
                    self.metadata_dirty |=
                        !titles_look_same(self.title.as_deref(), title.as_deref());
                    self.title = title;
                }
                TerminalEffect::Bell => {
                    drop(self.changes.try_send(SessionChange::Bell { id: self.id }));
                }
                TerminalEffect::ProgramStatus(report) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.status.apply(report);
                    self.status_program = writer;
                    self.publish_status();
                    self.forget_stop_when_working();
                }
                TerminalEffect::Progress(report) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.status.apply_progress(report);
                    self.status_program = writer;
                    self.publish_status();
                    self.forget_stop_when_working();
                }
                TerminalEffect::Reset => {
                    self.status.reset();
                    self.publish_status();
                }
                TerminalEffect::Context(signal) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.contexts.apply(signal, writer);
                    self.publish_context();
                }
                TerminalEffect::DesktopNotification { title, body } => {
                    if !self.reports_wait() {
                        drop(self.changes.try_send(SessionChange::Notification {
                            id: self.id,
                            title,
                            body,
                        }));
                    }
                }
            }
        }
        Ok(())
    }

    fn live_program(&self) -> Option<String> {
        self.status
            .live_program()
            .map(str::to_owned)
            .or_else(|| self.pty.foreground_program())
    }

    fn set_working_directory(&mut self, path: PathBuf) -> bool {
        if path == self.working_directory {
            return true;
        }
        let repository_dir = crate::worktree::main_repository(&path);
        if self
            .changes
            .try_send(SessionChange::Cwd {
                id: self.id,
                repository_dir: repository_dir.clone(),
                path: path.clone(),
            })
            .is_err()
        {
            return false;
        }
        self.canvas.moved_to(path.clone());
        self.working_directory = path;
        self.repository_directory = repository_dir;
        self.metadata_dirty = true;
        true
    }

    fn at_prompt(&self, program: Option<&str>) -> bool {
        program.is_none() && self.pty.foreground_is_child()
    }

    async fn accept_input(&mut self, connection: Uuid, mut write: PendingWrite) -> Option<Text> {
        let Ok(authorization) = self.subscribers.authorization(connection) else {
            if let Some(completion) = write.completion.take() {
                completion.send(Err(Error::Stale));
            }
            return None;
        };
        let taken = self
            .acted(Controller::Local(connection), authorization.clone())
            .await;
        write.authorization = Some(authorization);
        self.type_keys(write);
        taken.err().map(|error| {
            tracing::warn!(id = %self.id, %error, "typing did not bring the view's size");
            size_not_applied()
        })
    }

    async fn prepare_message(
        &mut self,
        write: &mut PendingWrite,
        expected: Option<crate::agents::Agent>,
    ) -> Result<()> {
        self.takes_message(expected)?;
        if write.bytes.as_ref() == b"\r" || write.bytes.starts_with(b"/") {
            return Ok(());
        }
        // A slow agent can read both writes together and mistake Enter for part of the paste.
        let text = std::str::from_utf8(&write.bytes)
            .map_err(|_| Error::Invalid("A message must be text.".to_owned()))?;
        let bytes = self.emulator.paste(text.to_owned()).await?;
        if bytes.len() > write.bytes.len() {
            write.budget.merge(PendingWrite::reserve(
                &self.input_budget,
                bytes.len(),
                write.bytes.len(),
            )?);
        }
        write.bytes = bytes.into();
        Ok(())
    }

    async fn accept_command_input(&mut self, mut write: PendingWrite, kind: InputKind) {
        let allowed = match kind {
            InputKind::Message => self.prepare_message(&mut write, None).await,
            InputKind::Prompt(agent) => self.prepare_message(&mut write, Some(agent)).await,
            InputKind::Keys if self.typing() => Err(Error::Text(someone_typing())),
            InputKind::Keys => Ok(()),
        };
        if let Err(error) = allowed {
            if let Some(completion) = write.completion.take() {
                completion.send(Err(error));
            }
            return;
        }
        self.set_stopped(false);
        self.resume = None;
        self.queue.push_back(write);
    }

    fn change_agent(&self, change: crate::agents::AgentSettings) -> Result<()> {
        let agent = self
            .live_program()
            .and_then(|program| crate::agents::Agent::named(&program))
            .ok_or_else(|| Error::Invalid(crate::agents::NO_RUNNING_AGENT.to_owned()))?;
        agent
            .live_lines(
                &change,
                self.face(),
                self.agent
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.permissions),
            )
            .map_err(Error::Invalid)?;
        self.changes
            .try_send(SessionChange::AgentChange {
                id: self.id,
                change,
            })
            .map_err(|_| Error::Busy)
    }

    fn takes_message(&self, expected: Option<crate::agents::Agent>) -> Result<()> {
        if self.typing() {
            return Err(Error::Text(someone_typing()));
        }
        let Some(agent) = self
            .live_program()
            .and_then(|program| crate::agents::Agent::named(&program))
        else {
            return Err(Error::Invalid(NO_AGENT.to_owned()));
        };
        if expected.is_some_and(|expected| expected != agent) {
            return Err(Error::Stale);
        }
        match self.status.summary() {
            Some(status) if status.state == ProgramState::Blocked => Err(Error::Text(agent_asks())),
            // Only a prompt bound to the same foreground agent can go to a CLI without status reports.
            None if expected.is_none() => Err(Error::Invalid(NO_AGENT.to_owned())),
            _ => Ok(()),
        }
    }

    async fn command(&mut self, command: Request) -> Option<Text> {
        match command {
            Request::Subscribe(reply) => {
                if reply.is_closed() {
                    return None;
                }
                let result = match self.emulator.checkpoint_data(true, u64::MAX).await {
                    Ok(cut) => self.subscribers.subscribe(
                        self.incarnation,
                        cut.checkpoint,
                        cut.applied_sequence,
                    ),
                    Err(error) => Err(error),
                };
                if let Err(Ok(subscription)) = reply.send(result) {
                    self.subscribers.remove(subscription.connection_id);
                }
                self.note_local_view();
            }
            Request::Checkpoint { connection, reply } => {
                if reply.is_closed() {
                    return None;
                }
                let result = self.capture_for(connection).await;
                drop(reply.send(result));
            }
            Request::Unsubscribe(connection) => {
                self.subscribers.remove(connection);
                self.note_local_view();
                return self.release(Controller::Local(connection)).await;
            }
            Request::Input { connection, write } => {
                return self.accept_input(connection, write).await;
            }
            Request::Paste {
                paste: Paste::Picture(picture),
                reply,
            } => {
                self.save_file(
                    None,
                    picture.into_file(),
                    false,
                    InputCompletion::Local(reply),
                );
            }
            Request::Paste {
                paste: Paste::Files(paths),
                reply,
            } => {
                let text = super::paste_text(&self.shell, paths.iter().map(PathBuf::as_path));
                self.paste_text(None, &text, InputCompletion::Local(reply))
                    .await;
            }
            Request::Send { write, kind } => self.accept_command_input(write, kind).await,
            Request::AwaitResume(guard) => {
                if self.typed_at.is_none() {
                    self.resume = Some(guard);
                }
            }
            Request::Resume(mut write) => {
                if !write.is_cancelled()
                    && self.takes_message(None).is_ok()
                    && self.status.summary().is_some_and(|status| {
                        matches!(status.state, ProgramState::Idle | ProgramState::Done)
                    })
                {
                    self.queue.push_back(write);
                } else if let Some(reply) = write.completion.take() {
                    reply.send(Err(Error::Stale));
                }
            }
            Request::Read { history, reply } => {
                if !reply.is_closed() {
                    drop(reply.send(self.emulator.text(history).await));
                }
            }
            Request::PrimaryHistory(reply) => {
                if !reply.is_closed() {
                    drop(reply.send(self.emulator.primary_history().await));
                }
            }
            Request::Resize {
                connection,
                size,
                geometry,
                claim,
                reply,
            } => {
                return self
                    .local_resize(connection, size, geometry, claim, reply)
                    .await;
            }
            Request::Focus {
                connection,
                focused,
                returning,
                reply,
            } => {
                if reply.is_closed() {
                    return None;
                }
                let (result, diverged) = match self.subscribers.authorization(connection) {
                    Ok(authorization) => {
                        self.focus_view(
                            Controller::Local(connection),
                            authorization,
                            focused,
                            !returning,
                        )
                        .await
                    }
                    Err(error) => (Err(error), false),
                };
                drop(reply.send(result));
                if diverged {
                    return Some(size_not_applied());
                }
            }
            Request::Interrupt(reply) => {
                if !reply.is_closed() {
                    self.resume = None;
                    drop(
                        reply.send(
                            self.pty
                                .request_shutdown(ShutdownStage::Interrupt)
                                .map_err(Error::from),
                        ),
                    );
                }
            }
            Request::Run { command, reply } => {
                let result = if self.at_prompt(self.live_program().as_deref()) {
                    self.enqueue(Bytes::from(format!("{}{command}\r", self.clear_line)), None)
                } else {
                    Err(Error::Refused(text!("This session runs a program.")))
                };
                if result.is_ok() {
                    self.resume = None;
                    self.typed_line = Some(TypedLine::now());
                }
                drop(reply.send(result));
            }
            Request::Start(line) => {
                self.start = Some(StartLine {
                    line,
                    since: tokio::time::Instant::now(),
                    early: VecDeque::new(),
                });
            }
            Request::Foreground { variable, reply } => {
                drop(reply.send(Ok(Foreground {
                    group: self.pty.foreground_process_group(),
                    variable: self.pty.foreground_variable(variable),
                    arguments: self.pty.foreground_arguments(),
                })));
            }
            Request::Account { group, account } => {
                if self.program.is_some()
                    && self.account != account
                    && self.pty.foreground_process_group() == group
                    && self
                        .changes
                        .try_send(SessionChange::Account {
                            id: self.id,
                            account,
                        })
                        .is_ok()
                {
                    self.account = account;
                    self.metadata_dirty = true;
                }
            }
            Request::Settings { group, settings } => {
                if self.program.is_some()
                    && self.agent.settings.as_ref() != Some(&settings)
                    && group.is_none_or(|group| self.pty.foreground_process_group() == Some(group))
                    && self
                        .changes
                        .try_send(SessionChange::Settings {
                            id: self.id,
                            settings: settings.clone(),
                        })
                        .is_ok()
                {
                    self.agent.settings = Some(settings);
                    self.metadata_dirty = true;
                }
            }
            Request::Pending(pending) => {
                if self.agent.pending != pending {
                    self.agent.pending = pending;
                    self.metadata_dirty = true;
                }
            }
            Request::OfferContinue => {
                self.rested = false;
                self.set_stopped(true);
            }
            Request::Changes(changes) => {
                if self.branch_changes != changes {
                    self.branch_changes = changes;
                    self.metadata_dirty = true;
                }
            }
        }
        None
    }

    async fn capture_for(&self, connection: Uuid) -> Result<CheckpointCut> {
        let authorization = self.subscribers.authorization(connection)?;
        let cut = self.emulator.checkpoint_data(true, u64::MAX).await?;
        if authorization.is_cancelled() {
            return Err(Error::Stale);
        }
        Ok(CheckpointCut {
            checkpoint: self.metadata_checkpoint(cut.checkpoint),
            next_sequence: cut.applied_sequence,
        })
    }

    async fn local_resize(
        &mut self,
        connection: Uuid,
        size: TerminalSize,
        geometry: Option<TerminalPixelGeometry>,
        claim: bool,
        reply: oneshot::Sender<Result<()>>,
    ) -> Option<Text> {
        if reply.is_closed() {
            return None;
        }
        let result = match self.subscribers.authorization(connection) {
            Ok(authorization) => {
                self.apply_resize(
                    Controller::Local(connection),
                    authorization,
                    size,
                    geometry,
                    claim,
                )
                .await
            }
            Err(error) => Err(ResizeError::Rejected(error)),
        };
        let (result, fatal) = match result {
            Ok(()) => (Ok(()), false),
            Err(error) => {
                let (error, fatal) = error.split();
                (Err(error), fatal)
            }
        };
        drop(reply.send(result));
        fatal.then(size_not_applied)
    }

    async fn host_request(&mut self, request: HostRequest) -> Option<Text> {
        match request {
            HostRequest::Bootstrap {
                request_id,
                history,
                image_data_bytes,
                reply,
            } => {
                if !reply.is_closed() {
                    let result = self
                        .emulator
                        .checkpoint_data(history, image_data_bytes)
                        .await
                        .map_err(|error| error.text())
                        .and_then(|cut| {
                            self.output
                                .send(PublishedFrame::BootstrapBarrier { request_id })
                                .map_err(|_| Text::plain("Terminal publication disconnected."))?;
                            Ok(CheckpointCut {
                                checkpoint: self.metadata_checkpoint(cut.checkpoint),
                                next_sequence: cut.applied_sequence,
                            })
                        });
                    drop(reply.send(result));
                }
            }
            HostRequest::ResetPresence { owner } => {
                self.viewers.reset(owner);
                self.local_view = self.subscribers.has_active();
                self.publish_presence();
            }
            HostRequest::Connected {
                connection_id,
                user_id,
                device_id,
                lifetime,
            } => {
                if self
                    .viewers
                    .connect(connection_id, user_id, device_id, lifetime)
                {
                    self.publish_presence();
                }
            }
            HostRequest::Document {
                connection_id,
                key,
                name,
                reply,
            } => self.document(connection_id, key, name, reply),
            HostRequest::Disconnected { connection_id } => {
                self.viewers.disconnect(connection_id);
                self.publish_presence();
                return self.release(Controller::Remote(connection_id)).await;
            }
            HostRequest::Control {
                connection_id,
                authorization,
                control,
                reply,
                ..
            } => {
                return self
                    .host_control(connection_id, authorization, control, reply)
                    .await;
            }
            HostRequest::File {
                authorization,
                file,
                to,
                following,
                reply,
                ..
            } => self.host_file(authorization, file, to, following, reply),
        }
        None
    }

    fn host_file(
        &mut self,
        authorization: CancellationToken,
        file: HostFile,
        to: FileUse,
        following: bool,
        reply: oneshot::Sender<std::result::Result<serde_json::Value, Text>>,
    ) {
        if authorization.is_cancelled() {
            drop(reply.send(Err(text!(
                "This connection to the session is no longer authorized."
            ))));
            return;
        }
        match (file, to) {
            (HostFile::Whole(file), FileUse::Paste) => {
                self.save_file(
                    Some(authorization),
                    file,
                    following,
                    InputCompletion::Remote(reply),
                );
            }
            (HostFile::Known { name, size, digest }, FileUse::Paste) => {
                let folder = self.files.clone();
                self.saving.spawn(async move {
                    let path = tokio::task::spawn_blocking(move || {
                        super::kept_file(&folder, &name, size, &digest)
                    })
                    .await
                    .map_err(|error| Error::Other(format!("The file was not found: {error}")));
                    SavedFile {
                        authorization: Some(authorization),
                        path,
                        following,
                        completion: InputCompletion::Remote(reply),
                    }
                });
            }
            (HostFile::Whole(file), FileUse::Canvas | FileUse::Page) => {
                self.viewers.take(file, to == FileUse::Page, reply);
            }
            (HostFile::Known { .. }, FileUse::Canvas | FileUse::Page) => {
                drop(reply.send(Ok(serde_json::json!({"missing": true}))));
            }
            (_, FileUse::Dosi) => {
                drop(reply.send(Err(crate::text::Text::plain("Not a Dosi session."))));
            }
        }
    }

    fn document(
        &self,
        connection_id: Uuid,
        key: String,
        name: String,
        reply: oneshot::Sender<std::result::Result<crate::canvas::PipeEnds, Text>>,
    ) {
        if key != crate::chat::CHAT_PIPE {
            self.viewers.open(connection_id, key, name, reply);
            return;
        }
        let (chat, person) = (self.chat.clone(), self.viewers.person(connection_id));
        tokio::spawn(async move {
            drop(reply.send(chat.attach(person, name).await));
        });
    }

    fn save_file(
        &mut self,
        authorization: Option<CancellationToken>,
        file: SentFile,
        following: bool,
        completion: InputCompletion,
    ) {
        let folder = self.files.clone();
        self.saving.spawn(async move {
            let path = tokio::task::spawn_blocking(move || super::keep_file(&folder, &file))
                .await
                .map_err(|error| Error::Other(format!("The file was not kept: {error}")))
                .and_then(|kept| kept.map(Some));
            SavedFile {
                authorization,
                path,
                following,
                completion,
            }
        });
    }

    async fn paste_saved(&mut self, saved: SavedFile) {
        let SavedFile {
            authorization,
            path,
            following,
            completion,
        } = saved;
        match path {
            Ok(Some(path)) => {
                let text = super::paste_text(&self.shell, [path.as_path()]);
                let text = if following { format!(" {text}") } else { text };
                self.paste_text(authorization, &text, completion).await;
            }
            Ok(None) => match completion {
                InputCompletion::Remote(reply) => {
                    drop(reply.send(Ok(serde_json::json!({"missing": true}))));
                }
                InputCompletion::Local(reply) => drop(reply.send(Err(Error::NotFound))),
            },
            Err(error) => completion.send(Err(error)),
        }
    }

    async fn paste_text(
        &mut self,
        authorization: Option<CancellationToken>,
        text: &str,
        completion: InputCompletion,
    ) {
        let write = if authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            Err(Error::Stale)
        } else {
            self.emulator
                .paste(text.to_owned())
                .await
                .and_then(|bytes| {
                    PendingWrite::new(Bytes::from(bytes), &self.input_budget, authorization)
                })
        };
        match write {
            Ok(mut write) => {
                write.completion = Some(completion);
                self.type_keys(write);
            }
            Err(error) => completion.send(Err(error)),
        }
    }

    async fn host_control(
        &mut self,
        connection_id: Uuid,
        authorization: CancellationToken,
        control: TerminalControl,
        reply: oneshot::Sender<std::result::Result<serde_json::Value, Text>>,
    ) -> Option<Text> {
        if authorization.is_cancelled() || reply.is_closed() {
            drop(reply.send(Err(text!(
                "This connection to the session is no longer authorized."
            ))));
            return None;
        }
        let mut fatal = false;
        let message = matches!(control, TerminalControl::Message { .. });
        let result = match control {
            TerminalControl::Input { bytes } | TerminalControl::Message { bytes } => {
                match PendingWrite::new(Bytes::from(bytes), &self.input_budget, Some(authorization))
                {
                    Ok(mut write) => {
                        write.completion = Some(InputCompletion::Remote(reply));
                        if message {
                            self.accept_command_input(write, InputKind::Message).await;
                        } else {
                            self.type_keys(write);
                        }
                        return None;
                    }
                    Err(error) => Err(error),
                }
            }
            TerminalControl::Resize {
                rows,
                cols,
                width_pixels,
                height_pixels,
                cell_width_pixels,
                cell_height_pixels,
                claim,
                ..
            } => {
                let geometry = host_geometry(
                    width_pixels,
                    height_pixels,
                    cell_width_pixels,
                    cell_height_pixels,
                );
                match (TerminalSize::new(rows, cols), geometry) {
                    (Ok(size), Ok(geometry)) => match self
                        .apply_resize(
                            Controller::Remote(connection_id),
                            authorization,
                            size,
                            geometry,
                            claim,
                        )
                        .await
                    {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            let (error, diverged) = error.split();
                            fatal = diverged;
                            Err(error)
                        }
                    },
                    (Err(error), _) => Err(Error::Invalid(error.to_string())),
                    (_, Err(error)) => Err(error),
                }
            }
            TerminalControl::Focus { focused } => {
                let (result, diverged) = self
                    .focus_view(
                        Controller::Remote(connection_id),
                        authorization,
                        focused,
                        false,
                    )
                    .await;
                fatal = diverged
                    || result
                        .as_ref()
                        .is_err_and(|error| !matches!(error, Error::Stale));
                result
            }
            TerminalControl::Interrupt => self
                .pty
                .request_shutdown(ShutdownStage::Interrupt)
                .map_err(Error::from),
            TerminalControl::Close => {
                self.host_stop_reply = Some(reply);
                return Some(text!("The session was closed."));
            }
            TerminalControl::Canvas { request } => {
                self.viewers.ask(connection_id, request, reply);
                return None;
            }
            TerminalControl::Agent { change } => self.change_agent(*change),
            TerminalControl::Seen => {
                if self.viewers.owns(connection_id) {
                    drop(self.changes.try_send(SessionChange::Seen { id: self.id }));
                }
                Ok(())
            }
            TerminalControl::Changes => self
                .changes
                .try_send(SessionChange::ShowChanges { id: self.id })
                .map_err(|_| Error::Busy),
        };
        let reason = result.as_ref().err().map(Error::text);
        drop(
            reply.send(
                result
                    .map(|()| serde_json::json!({"accepted":true}))
                    .map_err(|error| error.text()),
            ),
        );
        if fatal {
            return Some(
                reason.unwrap_or_else(|| text!("The terminal could not apply the control.")),
            );
        }
        None
    }

    async fn terminate(&mut self, buffer: &mut [u8]) -> std::result::Result<(), Text> {
        let mut readable = true;
        for (stage, grace) in [
            (ShutdownStage::Hangup, Duration::from_millis(500)),
            (ShutdownStage::Terminate, Duration::from_secs(2)),
            (ShutdownStage::Force, Duration::from_secs(2)),
        ] {
            drop(self.pty.request_shutdown(stage));
            let deadline = tokio::time::Instant::now() + grace;
            loop {
                tokio::select! {
                    result = self.pty.wait_within(deadline.saturating_duration_since(tokio::time::Instant::now())) => match result {
                        Ok(WaitOutcome::Reaped) => return Ok(()),
                        Ok(WaitOutcome::TimedOut) => break,
                        Err(error) => return Err(Text::plain(format!("Process termination was not confirmed: {error}"))),
                    },
                    read = self.reader.read(buffer), if readable => match read {
                        Ok(0) | Err(_) => readable = false,
                        Ok(count) => {
                            if self.apply_output(Bytes::copy_from_slice(&buffer[..count]), false).await.is_err() {
                                readable = false;
                            }
                        }
                    }
                }
            }
        }
        Err(text!("Process termination was not confirmed in time."))
    }

    async fn run(mut self) {
        let mut buffer = vec![0_u8; READ_BYTES];
        let mut upkeep = tokio::time::Instant::now() + BUSY_UPKEEP;
        let mut host_open = true;
        let mut canvas_open = true;
        let mut chat_open = true;
        let mut look_open = true;
        let mut screen_open = true;
        let reason = loop {
            if self.cancellation.is_cancelled() {
                break text!("The session stopped.");
            }
            let input = self.pending_input();
            let kept_up = tokio::select! {
                () = self.cancellation.cancelled() => break text!("The session stopped."),
                command = self.commands.recv() => match command {
                    Some(command) => { if let Some(reason) = self.command(command).await { break reason; } false }
                    None => break text!("Kodosi stopped."),
                },
                request = self.host.recv(), if host_open => {
                    if let Some(request) = request {
                        if let Some(reason) = self.host_request(request).await { break reason; }
                    } else {
                        host_open = false;
                    }
                    false
                },
                Some(saved) = self.saving.join_next(), if !self.saving.is_empty() => { if let Ok(saved) = saved { self.paste_saved(saved).await; } false }
                changed = self.canvas_state.changed(), if canvas_open => {
                    canvas_open = changed.is_ok();
                    if canvas_open {
                        self.canvas_due = true;
                        if self.canvas_state.borrow().view() != self.published_canvas {
                            self.publish_canvas();
                            self.publish_metadata();
                        }
                    }
                    false
                }
                changed = self.chat_linked.changed(), if chat_open => {
                    chat_open = changed.is_ok();
                    if chat_open && self.face() != self.published_chat.0 {
                        self.publish_chat();
                        self.publish_metadata();
                    }
                    false
                }
                changed = self.host_look.changed(), if look_open => { if changed.is_ok() { self.follow_look().await; } else { look_open = false; } false }
                changed = self.screen_available.changed(), if screen_open => { if changed.is_ok() { self.metadata_dirty = true; } else { screen_open = false; } false }
                transfer = self.reader.transfer(&mut buffer, input.as_deref()) => match transfer {
                    Ok(Transfer::Read(0)) => break text!("The session ended."),
                    Ok(Transfer::Read(count)) => {
                        let count = self.reader.read_rest(&mut buffer, count).await;
                        if let Err(error) = self.apply_output(Bytes::copy_from_slice(&buffer[..count]), true).await { break error.text(); }
                        false
                    }
                    Ok(Transfer::Wrote(count)) => { self.wrote(count); false }
                    Err(error) if error.raw_os_error() == Some(5) => break text!("The session ended."),
                    Err(error) => break Text::plain(error.to_string()),
                },
                () = tokio::time::sleep_until(upkeep) => { if let Some(reason) = self.maintain().await { break reason; } true }
            };
            let now = tokio::time::Instant::now();
            upkeep = if !kept_up {
                upkeep.min(now + BUSY_UPKEEP)
            } else if self.busy() {
                now + BUSY_UPKEEP
            } else {
                now + IDLE_UPKEEP
            };
        };
        self.cancellation.cancel();
        self.commands.close();
        self.host.close();
        self.queue.clear();
        while self.commands.try_recv().is_ok() {}
        while self.host.try_recv().is_ok() {}
        let completion = self.terminate(&mut buffer).await;
        if let Some(reply) = self.host_stop_reply.take() {
            drop(
                reply.send(
                    completion
                        .clone()
                        .map(|()| serde_json::json!({"stopped":true})),
                ),
            );
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            match tokio::time::timeout_at(deadline, self.reader.read(&mut buffer)).await {
                Ok(Ok(count)) if count > 0 => {
                    if self
                        .apply_output(Bytes::copy_from_slice(&buffer[..count]), false)
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                _ => break,
            }
        }
        let reason = completion.as_ref().err().map_or_else(
            || reason.clone(),
            |error| text!("{reason} {error}", reason = &reason, error = error),
        );
        self.subscribers.close(&reason, self.sequence);
        drop(self.output.send(PublishedFrame::Closed {
            reason: reason.clone(),
            final_sequence: self.sequence,
        }));
        drop(self.emulator.shutdown().await);
        drop(self.pty);
        self.saving.abort_all();
        self.completed.send_replace(Some(completion));
        drop(
            self.changes
                .send(SessionChange::Ended {
                    id: self.id,
                    reason,
                })
                .await,
        );
    }
}

fn host_geometry(
    width: u32,
    height: u32,
    cell_width: u32,
    cell_height: u32,
) -> Result<Option<TerminalPixelGeometry>> {
    if [width, height, cell_width, cell_height] == [0; 4] {
        return Ok(None);
    }
    TerminalPixelGeometry::new(width, height, cell_width, cell_height)
        .map(Some)
        .map_err(|error| Error::Invalid(error.to_string()))
}

#[cfg(all(test, unix))]
#[path = "session_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "session_windows_tests.rs"]
mod windows_tests;
