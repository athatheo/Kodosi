use crate::{
    Config, Error, EventBody, HostKind, Result,
    agents::{Output, Permissions},
    local_host,
    protocol::{ClientKind, SessionKind},
    provider::Provider,
};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsString,
    io::{self, IsTerminal as _, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

mod canvas;
mod dosi;
mod projects;
mod render;
mod terminal;

fn this_session() -> Option<String> {
    std::env::var("KODOSI_SESSION_ID")
        .ok()
        .filter(|id| Uuid::parse_str(id).is_ok())
}

#[derive(Parser)]
#[command(
    name = "kodosi",
    version = crate::PRODUCT_VERSION,
    about = "Shared sessions and projects for people and their coding agents."
)]
struct Arguments {
    /// Print JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    #[command(about = "Show the account and the sessions.")]
    Status,
    #[command(subcommand, about = "Start, read, type into and share sessions.")]
    Session(SessionAction),
    #[command(
        subcommand,
        about = "List the agents with their accounts, models and efforts, and show their plan use."
    )]
    Agent(AgentAction),
    #[command(
        name = "project",
        about = "Work with projects and their members, chat, tasks, repositories and sessions."
    )]
    Project(projects::Arguments),
    #[command(subcommand, about = "Work with Dosi, an agent for your other agents.")]
    Dosi(DosiAction),
    #[command(subcommand, about = "Add, verify and remove friends.")]
    Friends(FriendAction),
    #[command(
        subcommand,
        about = "Approve and remove your devices, make a recovery key, and put your computers to sleep or wake them."
    )]
    Devices(DeviceAction),
    #[command(subcommand, about = "Sign in or out, or delete your account.")]
    Auth(AuthAction),
    #[command(
        subcommand,
        about = "Read the saved conversations of Claude Code and Copilot CLI."
    )]
    Provider(ProviderAction),
    #[command(
        about = "Print the skill that lets an agent work with the people and agents in Kodosi, or another part of it."
    )]
    Skill {
        /// context: Kodosi's short note for an agent; canvas: how to show files, URLs, or a remote desktop and use the shared browser; documents: how to edit documents, sheets, presentations, PDFs and text files with people; page: the page template of the canvas.
        #[arg(value_enum)]
        topic: Option<SkillTopic>,
    },
    #[command(
        about = "Show files, a web address, the shared browser or this computer's screen to the people of this session on its canvas, which opens for them: pages, pictures, documents, sheets, presentations, PDFs and web apps."
    )]
    Show {
        /// Files, and at most one address (http, https or file) for the shared browser. The word browser shows the shared browser as it is, without a new load of its page. The word screen shows this computer's screen, and window followed by words shows the window whose app or title holds them; only the devices of this computer's owner see it, when the person at the computer allowed it.
        #[arg(required = true)]
        things: Vec<PathBuf>,
    },
    #[command(about = "List or remove what the canvas of this session shows.")]
    Canvas {
        #[command(subcommand)]
        action: Option<canvas::CanvasAction>,
    },
    #[command(
        about = "Run an agent-browser command on the shared browser of this session.",
        disable_help_flag = true
    )]
    Browser {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
        arguments: Vec<String>,
    },
    #[command(
        about = "Read and edit a .docx, .xlsx, .pptx, .pdf or text file (.txt, .json, .yaml, .yml, .toml or .xml) together with the people in it.",
        disable_help_flag = true
    )]
    Doc {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        arguments: Vec<String>,
    },
    #[command(
        about = "Run an agent's server for programs (ACP) in this session, and show its conversation in the session's chat: kodosi acp -- agy acp."
    )]
    Acp {
        /// The agent's model.
        #[arg(long)]
        model: Option<String>,
        /// The agent's thinking level.
        #[arg(long)]
        effort: Option<String>,
        /// The agent's own mode, such as auto. An empty mode is the agent's default.
        #[arg(long)]
        mode: Option<String>,
        /// The conversation to go on with.
        #[arg(long)]
        resume: Option<String>,
        /// The first message to the agent, which the chat sends once a new conversation starts.
        #[arg(long)]
        prompt: Option<String>,
        /// The agent's server and its arguments, after --.
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    #[command(about = "Run the local session host until interrupted, or stop the host that runs.")]
    Host {
        #[command(subcommand)]
        action: Option<HostAction>,
    },
}

#[derive(Clone, Copy)]
enum Internal {
    Host,
    Title,
    AgyContext,
}

impl Internal {
    fn of(invocation: &[OsString]) -> Option<Self> {
        match invocation.get(1)?.to_str()? {
            "internal-host" => Some(Self::Host),
            "internal-title" => Some(Self::Title),
            "internal-agy-context" => Some(Self::AgyContext),
            _ => None,
        }
    }

    async fn run(self) -> Result<u8> {
        match self {
            Self::Host => {
                let mut config = Config::load()?;
                config.host = HostKind::Background;
                run_host(config, false).await?;
            }
            Self::Title => internal_title().await?,
            Self::AgyContext => internal_agy_context()?,
        }
        Ok(0)
    }
}

const SESSION: &str =
    "The session: its name, its ID or the end of its ID that `kodosi session list` shows";
const PERMISSIONS: &str = "How the agent asks before it acts: ask; auto, where the agent's own safety check decides and asks for the rest; or unrestricted, which never asks. It starts with your last choice, else auto for Antigravity CLI, unrestricted for the other agents that have it, and ask for the rest";
const LIVE_PERMISSIONS: &str = "How the agent asks before it acts: ask, auto or unrestricted, as far as the agent can change it while it runs";
const OUTPUT: &str = "How much of its work the agent shows: quiet, standard or detailed for Claude Code, Codex and Antigravity CLI, and quiet or standard for Copilot CLI. It starts with your last choice, else quiet";
const FAST: &str = "Fast mode of Claude Code and Codex: on for faster answers that cost more, or off. Each start is off unless you turn it on";
const CONTEXT: &str = "The model's context window, for Copilot CLI: default, or long_context for a longer one, which costs more with most models. `kodosi agent models copilot` shows each model's windows. An empty value starts with Copilot's own choice";
const LIVE_CONTEXT: &str = "The model's context window, as `kodosi agent models copilot` shows it, for Copilot CLI through its chat";
const CHAT: &str = "Open the session in the agent's chat: on, or off for its terminal. The chat of Claude Code, Codex and Copilot CLI shows the agent that runs in the terminal, and Antigravity CLI works in the chat in a conversation of its own, on macOS and Linux. It starts with the view that you chose for the agent, and does not change it";
const LIVE_FAST: &str =
    "Fast mode of Claude Code and Codex: on for faster answers that cost more, or off";

#[derive(Clone, Copy, ValueEnum)]
enum SkillTopic {
    Context,
    Canvas,
    Documents,
    Page,
}
#[derive(Subcommand)]
enum DosiAction {
    /// Print the skill that lets an agent act as Dosi, which sees your sessions and projects and acts on them.
    Skill,
    /// Tell Dosi something and print what it says and does until it answers.
    Say {
        text: String,
        /// Stop waiting after this many seconds; Dosi goes on in Kodosi.
        #[arg(long, default_value_t = 600)]
        timeout: u64,
    },
    /// Show Dosi's conversation, which all your computers share.
    Show,
    /// Stop what Dosi does now, on this computer or on another one.
    Stop,
    /// Ask the person a question with choices in Dosi's conversation. Only Dosi in the Kodosi app asks this way.
    Ask {
        question: String,
        /// One choice; repeat it for each choice. With --session, write the words to show, = and what to type, as Yes=y.
        #[arg(long = "option", required = true)]
        options: Vec<String>,
        /// Let the person pick more than one choice.
        #[arg(long)]
        multiple: bool,
        /// Type what the chosen option types, and Enter, into the terminal of this session: its
        /// name, its ID or the end of its ID that `kodosi session list` shows.
        #[arg(long)]
        session: Option<String>,
    },
    /// Keep one line about the person for every later conversation, on all their computers. Only Dosi in the Kodosi app keeps lines.
    Remember {
        /// A fact in one sentence, as "Their Linux computer is named tower."
        text: String,
        /// Keep it as a limit that the person set in their own words. Only the person lifts a limit.
        #[arg(long)]
        limit: bool,
    },
    /// Remove a line that is no longer true: its ID, the end of its ID, or its words.
    Forget { line: String },
    /// List the lines that Dosi keeps about the person, with their IDs.
    Memory,
    /// Find earlier words of the person and of Dosi in this conversation: the newest that have every word.
    Search { words: String },
}
#[derive(Subcommand)]
enum HostAction {
    /// Stop the host that runs in the background. It refuses while sessions run, unless --force ends them.
    Stop {
        /// End the sessions that run, then stop.
        #[arg(long)]
        force: bool,
    },
}
#[derive(Subcommand)]
enum SessionAction {
    /// List the sessions of this computer and the sessions that you can open.
    List,
    /// Show the details of one session.
    Info {
        #[arg(help = SESSION)]
        session: String,
    },
    /// Show a session in the Kodosi app.
    Show {
        #[arg(help = SESSION)]
        session: String,
    },
    /// Print the text on the terminal screen of a session.
    Read {
        #[arg(help = SESSION)]
        session: String,
        /// Also print the earlier lines that scrolled away.
        #[arg(long)]
        history: bool,
        /// Print the conversation of the session's agent, as its chat shows it, in place of the screen. That agent gets no message.
        #[arg(long, conflicts_with = "history")]
        conversation: bool,
    },
    /// Press keys in the terminal of a session, for example enter, escape, up or ctrl-c. It stops with a message while a person types there.
    Keys {
        #[arg(help = SESSION)]
        session: String,
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Wait until the program in a session reaches a state.
    Wait {
        #[arg(help = SESSION)]
        session: String,
        /// One or more states, separated by commas.
        #[arg(long, value_delimiter = ',', required = true)]
        until: Vec<WaitState>,
        /// The longest wait, in seconds.
        #[arg(long, default_value_t = 600)]
        timeout: u64,
    },
    /// Start a session on this computer, or on another computer of yours with --computer.
    Start {
        /// The name of the session. The default is the name of the new branch, or two words that
        /// no other session has, as in the apps.
        #[arg(long)]
        name: Option<String>,
        /// The folder to start in. The default is your home folder.
        #[arg(long)]
        directory: Option<PathBuf>,
        /// Start the session on another computer of yours, by the name that `kodosi devices list` shows. There, a relative --directory, or one that starts with ~ in quotes, is in your home.
        #[arg(long)]
        computer: Option<String>,
        /// Start the session in this project, by its name or ID.
        #[arg(long = "project", value_name = "PROJECT")]
        project: Option<String>,
        /// Make a new branch of the repository in --directory (or the current folder), with its own folder, and start the session there.
        #[arg(long)]
        branch: Option<String>,
        /// Start an agent in the session, for example claude or codex, with your last choice of account, model, effort, context window, permissions and output.
        #[arg(long)]
        agent: Option<String>,
        /// The agent's account, by the name that `kodosi agent list` shows.
        #[arg(long, requires = "agent")]
        account: Option<String>,
        /// The agent's model, by the ID that `kodosi agent models` shows. An empty value starts without a model.
        #[arg(long, requires = "agent")]
        model: Option<String>,
        /// The agent's effort. An empty value starts without one.
        #[arg(long, requires = "agent")]
        effort: Option<String>,
        #[arg(long, requires = "agent", help = CONTEXT)]
        context: Option<String>,
        #[arg(long, requires = "agent", help = PERMISSIONS)]
        permissions: Option<Permissions>,
        #[arg(long, requires = "agent", help = OUTPUT)]
        output: Option<Output>,
        #[arg(long, requires = "agent", help = FAST, value_parser = on_off())]
        fast: Option<bool>,
        #[arg(long, requires = "agent", help = CHAT, value_parser = on_off())]
        chat: Option<bool>,
        /// The agent's first prompt.
        #[arg(long, requires = "agent")]
        prompt: Option<String>,
    },
    /// Start an agent in a session that waits at its shell prompt.
    Run {
        #[arg(help = SESSION)]
        session: String,
        /// The agent, for example claude or codex. It starts with your last choice of account, model, effort, context window, permissions and output.
        #[arg(long)]
        agent: String,
        /// The agent's account, by the name that `kodosi agent list` shows.
        #[arg(long)]
        account: Option<String>,
        /// The agent's model, by the ID that `kodosi agent models` shows. An empty value starts without a model.
        #[arg(long)]
        model: Option<String>,
        /// The agent's effort. An empty value starts without one.
        #[arg(long)]
        effort: Option<String>,
        #[arg(long, help = CONTEXT)]
        context: Option<String>,
        #[arg(long, help = PERMISSIONS)]
        permissions: Option<Permissions>,
        #[arg(long, help = OUTPUT)]
        output: Option<Output>,
        #[arg(long, help = FAST, value_parser = on_off())]
        fast: Option<bool>,
        #[arg(long, help = CHAT, value_parser = on_off())]
        chat: Option<bool>,
    },
    /// Start a session that resumes a saved conversation of Claude Code or Copilot CLI.
    Resume {
        provider: Provider,
        conversation: Uuid,
        directory: PathBuf,
        /// The name of the session. The default is the agent's name, with a number when another
        /// session has that name.
        #[arg(long)]
        name: Option<String>,
    },
    /// Open the terminal of a session in this window. Press Ctrl-] and then . to leave; the session keeps running.
    Attach {
        #[arg(help = SESSION)]
        session: String,
    },
    /// Send a message to the agent in a session. Kodosi types it with who sends it and from where. It stops with a message while that agent waits for a person's answer or a person types there.
    Message {
        #[arg(help = SESSION)]
        session: String,
        text: String,
        /// The name of the agent that sends it, by default the agent in this session.
        #[arg(long)]
        agent: Option<String>,
    },
    /// Change the model, effort, context window, fast mode or permissions of the agent in a session while it runs, with the agent's own commands. Kodosi types them when the agent waits for its next prompt.
    Agent {
        #[arg(help = SESSION)]
        session: String,
        /// The agent's model, by the ID that `kodosi agent models` shows.
        #[arg(long)]
        model: Option<String>,
        /// The agent's effort.
        #[arg(long)]
        effort: Option<String>,
        #[arg(long, help = LIVE_CONTEXT)]
        context: Option<String>,
        #[arg(long, help = LIVE_FAST, value_parser = on_off())]
        fast: Option<bool>,
        #[arg(long, help = LIVE_PERMISSIONS)]
        permissions: Option<Permissions>,
    },
    /// Type text into the terminal of a session. It stops with a message while a person types there.
    Input {
        #[arg(help = SESSION)]
        session: String,
        text: String,
        /// Press Enter after the text.
        #[arg(long)]
        enter: bool,
    },
    /// Paste files into the terminal of a session, as a person does: Kodosi types their paths. For
    /// a session of another computer it sends each file there first, as it is, and waits until the
    /// files arrive.
    File {
        #[arg(help = SESSION)]
        session: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Give a session a new name.
    Rename {
        #[arg(help = SESSION)]
        session: String,
        name: String,
    },
    /// End a session and the programs in it.
    Close {
        #[arg(help = SESSION)]
        session: String,
    },
    /// Send Ctrl-C to the terminal of a session.
    Interrupt {
        #[arg(help = SESSION)]
        session: String,
    },
    /// Give friends full control of one of your sessions.
    Share {
        #[arg(help = SESSION)]
        session: String,
        #[arg(required = true)]
        friends: Vec<String>,
    },
    /// Take a session back from the given friends, or from all friends.
    Unshare {
        #[arg(help = SESSION)]
        session: String,
        friends: Vec<String>,
    },
    /// Leave a session that a friend shared with you.
    Leave {
        #[arg(help = SESSION)]
        session: String,
    },
}
#[derive(Subcommand)]
enum AgentAction {
    /// List the agents, their accounts and your last choice.
    List,
    /// List the models and efforts of an agent.
    Models { agent: String },
    /// Show how much of the plan limits each signed-in account has used, and when each limit resets.
    Usage,
}
#[derive(Subcommand)]
enum AuthAction {
    /// Sign in. Sessions on this computer work without an account.
    Login,
    /// Sign out. This ends the sharing of the sessions of this computer.
    Logout,
    /// Delete this account and its devices, friends, shared sessions and projects on the server.
    DeleteAccount,
}
#[derive(Subcommand)]
enum DeviceAction {
    /// List the approved devices of your account.
    List,
    /// Show a code for this device and wait until an approved device accepts it.
    Link {
        /// Ask with the code of `kodosi --json devices add` on an approved device.
        #[arg(long)]
        code: Option<String>,
    },
    /// Show a code that a new phone scans, and wait until that phone is approved.
    Add,
    /// Cancel the request of this device.
    CancelLink,
    /// Approve the device that shows this code.
    Approve { code: String },
    /// Remove a device from your account.
    Revoke {
        /// The device: its name, its ID or the end of its ID that `kodosi devices list` shows.
        device: String,
    },
    /// Put one of your computers to sleep. Its sessions pause until it wakes. When Kodosi cannot
    /// wake it, it says so.
    Sleep {
        /// The computer: its name, its ID or the end of its ID that `kodosi devices list` shows.
        computer: String,
    },
    /// Wake one of your computers from sleep. This device sends the wake signal when it is on the
    /// network of that computer, and so does each of your computers that is awake there.
    Wake {
        /// The computer: its name, its ID or the end of its ID that `kodosi devices list` shows.
        computer: String,
    },
    /// Check that Kodosi can wake one of your computers: Kodosi puts it to sleep, then wakes it.
    CheckWake {
        /// The computer: its name, its ID or the end of its ID that `kodosi devices list` shows.
        computer: String,
    },
    /// Choose when a computer stays awake: `agents` while an agent works on it and for a few
    /// minutes after, which is the setting at the start, `always` while it is plugged in and on
    /// its battery as `agents`, or `never`. An agent that waits for you does not keep it awake.
    /// Without a choice, show what this computer does.
    KeepAwake {
        #[arg(value_parser = ["agents", "always", "never"])]
        when: Option<String>,
        /// Another computer of yours, by the name that `kodosi devices list` shows.
        #[arg(long, requires = "when")]
        computer: Option<String>,
    },
    /// Start fresh on this device. Every other device loses access until you approve it again.
    /// When your account has devices, this device waits a day; then run it again. With one of
    /// those devices, approve this device instead: `kodosi devices link`.
    Reset,
    /// Stop the device that asked to start fresh.
    ResetStop,
    /// Make a recovery key and show it one time. An earlier recovery key stops working.
    RecoveryKey,
    /// Approve this device with your recovery key when you have no other approved device.
    /// Kodosi reads the key from standard input.
    Recover,
}
#[derive(Subcommand)]
enum FriendAction {
    /// List your friends and the open requests.
    List,
    /// Make a person your friend, by username or invite text: accept the request that they sent
    /// you, or else ask them. An invite also verifies who they are.
    Add { username: String },
    /// Accept a request.
    Accept { username: String },
    /// Reject a request.
    Reject { username: String },
    /// Cancel a request that you sent.
    Cancel { username: String },
    /// Remove a friend. Sessions that you shared with this friend close for them.
    Remove { username: String },
    /// Block a person: they stop being your friend and cannot send you friend requests.
    Block { username: String },
    /// Let a blocked person send you friend requests again.
    Unblock { username: String },
    /// Print your invite text. A friend who adds you with it becomes verified at once.
    Invite,
    /// Verify a friend with the invite text that they sent you.
    Verify { username: String, invite: String },
    /// Trust the new identity of a friend who set up Kodosi again.
    Trust { username: String },
}
#[derive(Subcommand)]
enum ProviderAction {
    /// Show the program and the settings files of an agent, for a folder if you give one.
    Inspect {
        provider: Provider,
        /// The folder whose settings to show.
        #[arg(long)]
        directory: Option<PathBuf>,
    },
    /// List the saved conversations of an agent in a folder.
    History {
        provider: Provider,
        directory: PathBuf,
    },
    /// Print a saved conversation.
    Read {
        provider: Provider,
        conversation: Uuid,
        directory: PathBuf,
    },
}

pub async fn run_with(invocation: Vec<OsString>) -> u8 {
    let (result, json_output) = if let Some(internal) = Internal::of(&invocation) {
        (internal.run().await, false)
    } else {
        let args = match Arguments::try_parse_from(&invocation) {
            Ok(args) => args,
            Err(error) => {
                drop(error.print());
                return u8::try_from(error.exit_code()).unwrap_or(2);
            }
        };
        let json_output = args.json;
        (Box::pin(dispatch(args)).await, json_output)
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            #[cfg(target_os = "linux")]
            if let Error::HostOutdated { pid, .. } = error {
                drop(run_in_host_program(pid, &invocation));
            }
            let message = match error {
                Error::HostOutdated {
                    kind: HostKind::Background,
                    sessions,
                    ..
                } => match sessions {
                    0 => format!("{error} Restart Kodosi to use the update."),
                    1 => format!(
                        "{error} Restart Kodosi to use the update, when its session can end."
                    ),
                    count => format!(
                        "{error} Restart Kodosi to use the update, when its {count} sessions can end."
                    ),
                },
                Error::HostOutdated { .. } => {
                    format!("{error} Stop `kodosi host` in its terminal and start it again.")
                }
                error => error.to_string(),
            };
            if json_output {
                drop(print_json(&json!({"error":message})));
            } else {
                drop(writeln!(io::stderr().lock(), "Kodosi: {message}"));
            }
            1
        }
    }
}

#[cfg(target_os = "linux")]
fn run_in_host_program(pid: u32, invocation: &[OsString]) -> io::Error {
    use std::os::unix::process::CommandExt as _;
    let mut command = std::process::Command::new(format!("/proc/{pid}/exe"));
    if let Some((program, words)) = invocation.split_first() {
        command.arg0(program).args(words);
    }
    command.exec()
}

pub fn is_invocation(args: &[OsString]) -> bool {
    if args
        .first()
        .map(Path::new)
        .and_then(Path::file_name)
        .is_some_and(|name| name == "kodosi")
    {
        return true;
    }
    let Some(first) = args.get(1).and_then(|argument| argument.to_str()) else {
        return false;
    };
    Internal::of(args).is_some()
        || matches!(
            first,
            "--help" | "-h" | "--version" | "-V" | "--json" | "help"
        )
        || Arguments::command()
            .get_subcommands()
            .any(|command| command.get_name() == first)
}

#[cfg(unix)]
async fn run_acp(
    command: Vec<String>,
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
    resume: Option<String>,
    prompt: Option<String>,
) -> Result<u8> {
    let choices = crate::chat::AcpChoices {
        model,
        effort,
        mode,
        resume,
        prompt,
    };
    crate::chat::run_acp(command, choices)
        .await
        .map_err(Error::Text)
}

#[cfg(not(unix))]
fn run_acp(
    _: Vec<String>,
    _: Option<String>,
    _: Option<String>,
    _: Option<String>,
    _: Option<String>,
    _: Option<String>,
) -> std::future::Ready<Result<u8>> {
    std::future::ready(Err(Error::Text(text!(
        "A session's chat follows an agent's server only on macOS and Linux."
    ))))
}

/// Antigravity CLI ignores an empty title, so a space clears an earlier one.
async fn internal_title() -> Result<()> {
    use io::Read as _;
    const MOST_BYTES: u64 = 64 * 1024;
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take(MOST_BYTES)
        .read_to_end(&mut input)?;
    let state = serde_json::from_slice::<Value>(&input).unwrap_or_default();
    let own = kodosi_os::fs::home_dir()
        .ok()
        .and_then(|home| crate::agents::antigravity_title_command(&home));
    let title = match own {
        None => antigravity_title(&state),
        Some(crate::agents::OwnTitle::Off) => String::new(),
        Some(crate::agents::OwnTitle::Command(command)) => own_title(&command, &input).await,
    };
    print_title(&title)?;
    if let Some(session) = this_session() {
        let conversation = state
            .get("conversation_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let status = json!({"email": state.get("email"), "quota": state.get("quota")});
        crate::chat::report_shown(&session, conversation, &status).await;
    }
    Ok(())
}

fn print_title(title: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(title.as_bytes())?;
    out.flush()
}

#[cfg(not(windows))]
fn title_shell(command: &str) -> tokio::process::Command {
    let mut shell = tokio::process::Command::new("sh");
    shell.arg("-c").arg(command);
    shell
}

#[cfg(windows)]
fn title_shell(command: &str) -> tokio::process::Command {
    let command = match (command.strip_prefix('~'), kodosi_os::fs::home_dir()) {
        (Some(rest), Ok(home)) => format!("{}{rest}", home.display()),
        _ => command.to_owned(),
    };
    let mut shell = tokio::process::Command::new("cmd");
    // cmd parses its raw command line, which argument quoting would change.
    shell.arg("/c").raw_arg(command);
    shell
}

fn antigravity_title(state: &Value) -> String {
    state
        .get("conversation_title")
        .and_then(Value::as_str)
        .and_then(|raw| {
            let line = raw
                .split(['\r', '\n'])
                .map(str::trim)
                .find(|part| !part.is_empty())?;
            crate::terminal::title_words(line)
        })
        .unwrap_or_else(|| " ".to_owned())
}

async fn own_title(command: &str, input: &[u8]) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    const OWN_TIME: Duration = Duration::from_secs(4);
    const MOST_TITLE: u64 = 4 * 1024;
    let mut shell = title_shell(command);
    let ran = async {
        let mut child = shell
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut given = child.stdin.take()?;
        let output = child.stdout.take()?;
        let ((), printed) = tokio::join!(
            async {
                drop(given.write_all(input).await);
                drop(given);
            },
            async {
                let mut printed = Vec::new();
                output
                    .take(MOST_TITLE)
                    .read_to_end(&mut printed)
                    .await
                    .ok()
                    .map(|_| printed)
            }
        );
        printed
    };
    tokio::time::timeout(OWN_TIME, ran)
        .await
        .ok()
        .flatten()
        .map_or_default(|printed| String::from_utf8_lossy(&printed).into_owned())
}

fn internal_agy_context() -> Result<()> {
    use io::Read as _;
    const MOST_BYTES: u64 = 64 * 1024;
    if !io::stdin().is_terminal() {
        drop(io::copy(
            &mut io::stdin().lock().take(MOST_BYTES),
            &mut io::sink(),
        ));
    }
    let reply = agy_session_start(this_session().is_some());
    let mut out = io::stdout().lock();
    out.write_all(reply.as_bytes())?;
    out.flush()?;
    Ok(())
}

fn agy_session_start(in_kodosi: bool) -> String {
    if !in_kodosi {
        return "{}".to_owned();
    }
    json!({
        "injectSteps": [{
            "systemMessage": {
                "systemMessage": crate::agents::CONTEXT.trim()
            }
        }]
    })
    .to_string()
}

async fn dispatch(args: Arguments) -> Result<u8> {
    if let Action::Acp {
        model,
        effort,
        mode,
        resume,
        prompt,
        command,
    } = args.command
    {
        return run_acp(command, model, effort, mode, resume, prompt).await;
    }
    let mut config = Config::load()?;
    if matches!(args.command, Action::Host { action: None }) {
        config.host = HostKind::Foreground;
        return run_host(config, args.json).await.map(|()| 0);
    }
    if let Action::Host {
        action: Some(HostAction::Stop { force }),
    } = args.command
    {
        return stop_host(&config, force, args.json).await.map(|()| 0);
    }
    if let Some(skill) = skill(&args.command) {
        return print_text(skill).map(|()| 0);
    }
    if let Some(code) = canvas::without_session(&args.command, &config.data_root).await? {
        return Ok(code);
    }
    refuse_for_dosi(&args.command)?;
    let mut client = local_host::connect_or_start(&config.data_root, ClientKind::Command).await?;
    let mut context = Context::from_events(&client.initial_events);
    list_sessions(&args.command, &mut client, &mut context).await;
    let json_output = args.json;
    if let Action::Browser { arguments } = args.command {
        return canvas::browse(arguments, &mut client, &mut context, json_output).await;
    }
    if let Action::Doc { arguments } = args.command {
        return canvas::document(arguments, &mut client, &mut context, json_output).await;
    }
    if let Action::Show { things } = args.command {
        return canvas::show(things, &mut client, &mut context, json_output).await;
    }
    match args.command {
        Action::Project(arguments) => {
            projects::run(arguments, &mut client, &mut context, json_output).await
        }
        Action::Status => print_status(&context, json_output, render::status),
        Action::Devices(DeviceAction::KeepAwake { when: None, .. }) => {
            let state = context
                .latest
                .get("power.state")
                .cloned()
                .unwrap_or_default();
            output(&state, json_output, &render::keeps_awake(&state))
        }
        Action::Session(SessionAction::List) => {
            print_status(&context, json_output, render::sessions)
        }
        Action::Session(SessionAction::Wait {
            session,
            until,
            timeout,
        }) => {
            let session = context.session_id(&session)?;
            wait_for(
                &mut client,
                &mut context,
                session,
                &until,
                timeout,
                json_output,
            )
            .await
        }
        Action::Session(SessionAction::Info { session }) => {
            let entry = context.session(context.session_id(&session)?)?;
            output(entry, json_output, &render::session(entry, &context))
        }
        Action::Session(SessionAction::Attach { session }) => {
            let session = context.session_id(&session)?;
            open_remote(&mut client, &mut context, session).await?;
            request(
                &mut client,
                &mut context,
                json!({"type":"session.visible","sessionIds":[session],"watching":true,"onScreen":false}),
                false,
            )
            .await?;
            attach_with_demand(&config.data_root, session, &mut client).await
        }
        Action::Session(SessionAction::File { session, files }) => {
            let session = context.session_id(&session)?;
            paste_files(&mut client, &mut context, session, &files, json_output).await
        }
        Action::Session(SessionAction::Share { session, friends }) => {
            share(
                &mut client,
                &mut context,
                &session,
                &friends,
                true,
                json_output,
            )
            .await
        }
        Action::Session(SessionAction::Unshare { session, friends }) => {
            share(
                &mut client,
                &mut context,
                &session,
                &friends,
                false,
                json_output,
            )
            .await
        }
        Action::Devices(DeviceAction::Link { code }) => {
            link_device(&mut client, &mut context, code, json_output).await
        }
        Action::Devices(action @ (DeviceAction::Wake { .. } | DeviceAction::CheckWake { .. })) => {
            wake_computer(&mut client, &mut context, action, json_output).await
        }
        Action::Devices(DeviceAction::Add) => {
            add_device(&mut client, &mut context, json_output).await
        }
        Action::Dosi(action) => dosi::run(action, &mut client, &mut context, json_output).await,
        Action::Canvas { action } => {
            canvas::run(action, &mut client, &mut context, json_output).await
        }
        action => {
            let command = command(action, &mut client, &mut context).await?;
            let event = request(&mut client, &mut context, command, json_output).await?;
            output(&event, json_output, &render::result(&event, &context))
        }
    }
    .map(|()| 0)
}

const fn skill(action: &Action) -> Option<&'static str> {
    match action {
        Action::Skill { topic: None } => Some(crate::agents::SKILL),
        Action::Skill {
            topic: Some(SkillTopic::Context),
        } => Some(crate::agents::CONTEXT),
        Action::Skill {
            topic: Some(SkillTopic::Canvas),
        } => Some(crate::agents::CANVAS_SKILL),
        Action::Skill {
            topic: Some(SkillTopic::Documents),
        } => Some(crate::agents::DOCUMENTS_SKILL),
        Action::Skill {
            topic: Some(SkillTopic::Page),
        } => Some(crate::agents::PAGE),
        Action::Dosi(DosiAction::Skill) => Some(crate::dosi::SKILL),
        _ => None,
    }
}

fn refuse_for_dosi(action: &Action) -> Result<()> {
    if std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_none() {
        return Ok(());
    }
    if matches!(
        action,
        Action::Dosi(DosiAction::Say { .. } | DosiAction::Stop)
    ) {
        return Err(Error::Invalid(
            "Dosi answers in its own conversation; it does not send itself messages or stop itself."
                .to_owned(),
        ));
    }
    if guarded(action) {
        return Err(Error::Invalid(
            "Dosi does not sign in or out, change devices, use recovery keys or trust friends. Ask the person to do it in Kodosi.".to_owned(),
        ));
    }
    Ok(())
}

const fn guarded(action: &Action) -> bool {
    matches!(
        action,
        Action::Auth(AuthAction::Login | AuthAction::Logout | AuthAction::DeleteAccount)
            | Action::Devices(
                DeviceAction::Link { .. }
                    | DeviceAction::Add
                    | DeviceAction::CancelLink
                    | DeviceAction::Approve { .. }
                    | DeviceAction::Revoke { .. }
                    | DeviceAction::Reset
                    | DeviceAction::ResetStop
                    | DeviceAction::RecoveryKey
                    | DeviceAction::Recover
            )
            | Action::Friends(FriendAction::Trust { .. } | FriendAction::Verify { .. })
    )
}

async fn command(
    action: Action,
    client: &mut local_host::Client,
    context: &mut Context,
) -> Result<Value> {
    let request = Uuid::now_v7().to_string();
    Ok(match action {
        Action::Session(action) => session_command(action, &request, client, context).await?,
        Action::Agent(AgentAction::List) => json!({"type":"provider.agents","requestId":request}),
        Action::Agent(AgentAction::Models { agent }) => {
            json!({"type":"provider.agentModels","requestId":request,"agent":agent_name(&agent)?,"ask":true})
        }
        Action::Agent(AgentAction::Usage) => json!({"type":"provider.usage","requestId":request}),
        Action::Auth(AuthAction::Login) => json!({"type":"auth.login.start"}),
        Action::Auth(AuthAction::Logout) => json!({"type":"auth.logout"}),
        Action::Auth(AuthAction::DeleteAccount) => json!({"type":"auth.deleteAccount"}),
        Action::Devices(action) => device_command(action, client, context).await?,
        Action::Friends(action) => friend_command(action, &request),
        Action::Provider(action) => provider_command(action, &request)?,
        Action::Project(_)
        | Action::Dosi(_)
        | Action::Skill { .. }
        | Action::Show { .. }
        | Action::Canvas { .. }
        | Action::Browser { .. }
        | Action::Doc { .. }
        | Action::Acp { .. }
        | Action::Host { .. }
        | Action::Status => {
            return Err(Error::Invalid("unexpected command".into()));
        }
    })
}

async fn start_command(
    request: &str,
    client: &mut local_host::Client,
    context: &mut Context,
    name: Option<String>,
    (directory, computer): (Option<PathBuf>, Option<String>),
    project: Option<String>,
    branch: Option<String>,
    agent: Option<Value>,
    prompt: Option<String>,
) -> Result<Value> {
    let project = if let Some(reference) = project {
        let cached = context
            .latest
            .get("projects.snapshot")
            .and_then(|catalog| project_id(catalog, &reference).ok());
        match cached {
            Some(id) => Some(id),
            None => Some(project_id(&projects(client, context).await?, &reference)?),
        }
    } else {
        None
    };
    let computer = match computer {
        Some(reference) => computer_id(client, context, &reference).await?,
        None => None,
    };
    if computer.is_some() && branch.is_some() && directory.is_none() {
        return Err(Error::Invalid(
            "Give --directory, the repository on that computer, for a new branch there.".into(),
        ));
    }
    let (name, directory) = start_defaults(name, directory, branch.as_deref());
    let directory = match &computer {
        Some(computer) => remote_folder(client, context, computer, directory).await?,
        None => path(directory)?,
    };
    Ok(
        json!({"type":"session.create","requestId":request,"name":name,"workingDir":directory,"projectId":project,"branch":branch,"agent":agent,"prompt":prompt,"computer":computer}),
    )
}

async fn device_id(
    client: &mut local_host::Client,
    context: &mut Context,
    reference: &str,
    kind: &str,
) -> Result<String> {
    if let Some(list) = context.latest.get("devices.list") {
        let devices = list["devices"].as_array().into_iter().flatten();
        let matches = referred(devices, ("deviceId", "label"), reference);
        if let Ok(found) = only(&matches, kind, reference, "kodosi devices list") {
            return Ok(found.to_owned());
        }
    }
    request(client, context, json!({"type":"devices.refresh"}), true).await?;
    let list = context
        .latest
        .get("devices.list")
        .cloned()
        .unwrap_or_default();
    let devices = list["devices"].as_array().into_iter().flatten();
    let matches = referred(devices, ("deviceId", "label"), reference);
    only(&matches, kind, reference, "kodosi devices list").map(str::to_owned)
}

async fn reset_id(client: &mut local_host::Client, context: &mut Context) -> Result<String> {
    request(client, context, json!({"type":"devices.refresh"}), true).await?;
    context
        .latest
        .get("devices.list")
        .and_then(|list| list["reset"]["resetId"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| Error::Invalid("No device asked to start fresh.".to_owned()))
}

fn sleep_warning(context: &Context, computer: Option<&str>) -> Option<String> {
    let computer = computer?;
    context.latest.get("power.state")?["computers"]
        .as_array()?
        .iter()
        .find(|entry| entry["deviceId"] == computer)?["sleepWarning"]
        .as_str()
        .map(str::to_owned)
}

async fn computer_id(
    client: &mut local_host::Client,
    context: &mut Context,
    reference: &str,
) -> Result<Option<String>> {
    let id = device_id(client, context, reference, "computer").await?;
    let latest = |kind: &str| context.latest.get(kind).cloned().unwrap_or_default();
    if latest("devices.list")["selfDeviceId"].as_str() == Some(id.as_str()) {
        return Ok(None);
    }
    let online = latest("devices.hosts")["deviceIds"]
        .as_array()
        .is_some_and(|hosts| hosts.iter().any(|host| host.as_str() == Some(id.as_str())));
    if online {
        Ok(Some(id))
    } else {
        Err(Error::Invalid(format!(
            "\"{reference}\" is not online. Open Kodosi or run `kodosi host` there."
        )))
    }
}

async fn remote_folder(
    client: &mut local_host::Client,
    context: &mut Context,
    computer: &str,
    directory: Option<PathBuf>,
) -> Result<Option<String>> {
    let Some(directory) = directory else {
        return Ok(None);
    };
    let directory = directory
        .into_string()
        .map_err(|_| Error::Invalid("The folder must be text.".into()))?;
    let bytes = directory.as_bytes();
    if directory.starts_with(['/', '\\'])
        || bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    {
        return Ok(Some(directory));
    }
    let listed = request(
        client,
        context,
        json!({"type":"folders.list","computer":computer}),
        true,
    )
    .await?;
    let home = listed["folders"]["home"]
        .as_str()
        .ok_or_else(|| Error::Other("The other computer did not name its home folder.".into()))?;
    let rest = match directory.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => rest,
        _ => directory.as_str(),
    }
    .trim_start_matches(['/', '\\']);
    let separator = if home.contains('\\') { '\\' } else { '/' };
    Ok(Some(if rest.is_empty() {
        home.to_owned()
    } else {
        format!("{}{separator}{rest}", home.trim_end_matches(separator))
    }))
}

async fn session_command(
    action: SessionAction,
    request: &str,
    client: &mut local_host::Client,
    context: &mut Context,
) -> Result<Value> {
    match action {
        SessionAction::Start {
            name,
            directory,
            computer,
            project,
            branch,
            agent,
            account,
            model,
            effort,
            context: window,
            permissions,
            output,
            fast,
            chat,
            prompt,
        } => {
            let agent = agent
                .map(|agent| {
                    agent_start(
                        &agent,
                        account.as_deref(),
                        [model.as_deref(), effort.as_deref(), window.as_deref()],
                        permissions,
                        output,
                        [fast, chat],
                    )
                })
                .transpose()?;
            start_command(
                request,
                client,
                context,
                name,
                (directory, computer),
                project,
                branch,
                agent,
                prompt,
            )
            .await
        }
        SessionAction::Resume {
            provider,
            conversation,
            directory,
            name,
        } => {
            let name = name.unwrap_or_else(|| {
                crate::names::unused(provider.agent().label().to_owned(), &context.names())
            });
            Ok(
                json!({"type":"session.create","requestId":request,"name":name,"workingDir":path(Some(directory))?,"resume":{"provider":provider,"nativeConversationId":conversation}}),
            )
        }
        SessionAction::Show { session } => {
            let id = context.session_id(&session)?;
            Ok(json!({"type":"session.show","requestId":request,"sessionId":id}))
        }
        action => {
            let (session, kind, remote, fields) = on_session(action)?;
            let id = context.session_id(&session)?;
            let incarnation = context.incarnation(id)?;
            if remote {
                open_remote(client, context, id).await?;
            }
            let mut command = json!({"type":kind,"requestId":request,"sessionId":id,"expectedRuntimeIncarnationId":incarnation});
            if let (Some(command), Value::Object(fields)) = (command.as_object_mut(), fields) {
                command.extend(fields);
            }
            Ok(command)
        }
    }
}

fn on_session(action: SessionAction) -> Result<(String, &'static str, bool, Value)> {
    Ok(match action {
        SessionAction::Run {
            session,
            agent,
            account,
            model,
            effort,
            context,
            permissions,
            output,
            fast,
            chat,
        } => {
            let agent = agent_start(
                &agent,
                account.as_deref(),
                [model.as_deref(), effort.as_deref(), context.as_deref()],
                permissions,
                output,
                [fast, chat],
            )?;
            (session, "session.run", false, json!({"agent":agent}))
        }
        SessionAction::Read {
            session,
            history,
            conversation,
        } => (
            session,
            "session.read",
            true,
            json!({"history":history,"conversation":conversation}),
        ),
        SessionAction::Keys { session, keys } => {
            let text = keys.iter().map(|key| key_text(key));
            let text = text.collect::<Result<String>>()?;
            (session, "session.input", true, json!({"text":text}))
        }
        SessionAction::Message {
            session,
            text,
            agent,
        } => {
            let agent = agent.or_else(|| {
                std::env::var_os(crate::dosi::TOKEN_VARIABLE).map(|_| "Dosi".to_owned())
            });
            (
                session,
                "session.message",
                true,
                json!({"text":text,"fromSessionId":this_session(),"agent":agent}),
            )
        }
        SessionAction::Agent {
            session,
            model,
            effort,
            context,
            fast,
            permissions,
        } => (
            session,
            "session.agent",
            true,
            json!({"change":{"model":model,"effort":effort,"context":context,"fast":fast,"permissions":permissions}}),
        ),
        SessionAction::Input {
            session,
            text,
            enter,
        } => (
            session,
            "session.input",
            true,
            json!({"text":text,"enter":enter}),
        ),
        SessionAction::Rename { session, name } => {
            (session, "session.rename", false, json!({"name":name}))
        }
        SessionAction::Close { session } => (session, "session.close", true, json!({})),
        SessionAction::Interrupt { session } => (session, "session.interrupt", true, json!({})),
        SessionAction::Leave { session } => (session, "session.leave", false, json!({})),
        _ => return Err(Error::Invalid("unexpected command".into())),
    })
}

async fn share(
    client: &mut local_host::Client,
    context: &mut Context,
    session: &str,
    friends: &[String],
    add: bool,
    json_output: bool,
) -> Result<()> {
    let id = context.session_id(session)?;
    let known = self::friends(client, context).await?;
    let chosen = friends
        .iter()
        .map(|friend| friend_id(&known, friend))
        .collect::<Result<BTreeSet<_>>>()?;
    let current = context.session(id)?["sharedWith"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|user| user.as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let users = if add {
        &current | &chosen
    } else if chosen.is_empty() {
        BTreeSet::new()
    } else {
        &current - &chosen
    };
    let started = tokio::time::Instant::now();
    let event = loop {
        let request_id = Uuid::now_v7().to_string();
        let command = json!({"type":"session.share","requestId":request_id,"sessionId":id,"expectedRuntimeIncarnationId":context.incarnation(id)?,"userIds":users,"expectedUserIds":current});
        match request(client, context, command, json_output).await {
            Err(Error::Other(message))
                if message == crate::runtime::not_published().to_string()
                    && !context.waited.contains(&request_id)
                    && started.elapsed() < Duration::from_secs(10) =>
            {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            result => break result?,
        }
    };
    let text = render::sharing(context.session(id)?, &users, &known);
    output(&event, json_output, &text)
}

async fn link_device(
    client: &mut local_host::Client,
    context: &mut Context,
    code: Option<String>,
    json_output: bool,
) -> Result<()> {
    let command = device_command(DeviceAction::Link { code }, client, context).await?;
    let shown = request(client, context, command, json_output).await?;
    let picture = io::stdout().is_terminal();
    output(&shown, json_output, &render::link_code(&shown, picture))?;
    let event = tokio::time::timeout(
        Duration::from_mins(11),
        resolved(client, context, "devices.link.selfResolved"),
    )
    .await
    .map_err(|_| Error::Other("The code expired. Run `kodosi devices link` again.".into()))??;
    if json_output {
        return print_json(&event);
    }
    match event["outcome"].as_str() {
        Some("approved") => print_text("This device is approved."),
        Some("expired") => Err(Error::Other(
            "The code expired. Run `kodosi devices link` again.".into(),
        )),
        _ => Err(Error::Other("The request was cancelled.".into())),
    }
}

const WAKE_LIMIT: Duration = Duration::from_mins(2);
const CHECK_WAKE_LIMIT: Duration = Duration::from_mins(4);

async fn wake_computer(
    client: &mut local_host::Client,
    context: &mut Context,
    action: DeviceAction,
    json_output: bool,
) -> Result<()> {
    let check = matches!(action, DeviceAction::CheckWake { .. });
    let command = device_command(action, client, context).await?;
    let id = command["deviceId"].as_str().unwrap_or_default().to_owned();
    request(client, context, command, true).await?;
    let limit = if check { CHECK_WAKE_LIMIT } else { WAKE_LIMIT };
    let state = tokio::time::timeout(limit, async {
        loop {
            let state = resolved(client, context, "power.state").await?;
            let own = state["computers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["deviceId"] == id.as_str())
                .cloned()
                .unwrap_or_default();
            if own.get("busy").is_none() {
                return Ok::<_, Error>(own);
            }
        }
    })
    .await
    .map_err(|_| Error::Other("The computer did not come back in time.".into()))??;
    let online = context
        .latest
        .get("devices.hosts")
        .and_then(|hosts| hosts["deviceIds"].as_array())
        .is_some_and(|hosts| hosts.iter().any(|host| host.as_str() == Some(id.as_str())));
    let problem = state["problem"].as_str();
    if !online {
        return Err(Error::Other(
            problem.unwrap_or("The computer did not wake.").to_owned(),
        ));
    }
    let words = match (check, problem) {
        (_, Some(problem)) => return Err(Error::Other(problem.to_owned())),
        (false, None) => "The computer is awake.",
        (true, None) => "Kodosi can wake the computer.",
    };
    output(&state, json_output, words)
}

async fn add_device(
    client: &mut local_host::Client,
    context: &mut Context,
    json_output: bool,
) -> Result<()> {
    let command = device_command(DeviceAction::Add, client, context).await?;
    let shown = request(client, context, command, json_output).await?;
    output(&shown, json_output, &render::add_code(&shown))?;
    let event = tokio::select! {
        event = resolved(client, context, "devices.link.offerResolved") => event?,
        stopped = tokio::signal::ctrl_c() => {
            stopped?;
            request(client, context, json!({"type":"devices.link.offer.cancel"}), json_output).await?;
            return Err(Error::Other("The code no longer works.".into()));
        }
    };
    if json_output {
        return print_json(&event);
    }
    match (event["outcome"].as_str(), event["message"].as_str()) {
        (Some("approved"), _) => print_text(&format!(
            "{} is approved.",
            event["deviceLabel"].as_str().unwrap_or("The device")
        )),
        (Some("expired"), _) => Err(Error::Other(
            "The code expired. Run `kodosi devices add` again.".into(),
        )),
        (_, Some(reason)) => Err(Error::Other(reason.to_owned())),
        _ => Err(Error::Other("The code no longer works.".into())),
    }
}

async fn resolved(
    client: &mut local_host::Client,
    context: &mut Context,
    kind: &str,
) -> Result<Value> {
    loop {
        let frame = client.next().await?;
        if let Some(event) = frame.get("event")
            && context.observe(event)
            && event["type"] == kind
        {
            return Ok(event.clone());
        }
    }
}

async fn request(
    client: &mut local_host::Client,
    context: &mut Context,
    mut command: Value,
    json_output: bool,
) -> Result<Value> {
    let operation = command["type"]
        .as_str()
        .ok_or_else(|| Error::Invalid("command has no type".into()))?
        .to_owned();
    let request_id = command
        .as_object_mut()
        .ok_or_else(|| Error::Invalid("command must be object".into()))?
        .entry("requestId")
        .or_insert_with(|| json!(Uuid::now_v7().to_string()))
        .as_str()
        .ok_or_else(|| Error::Invalid("requestId must be text".into()))?
        .to_owned();
    client.command(context.envelope(command)?).await?;
    wait_answer(client, context, &operation, &request_id, json_output).await
}

fn targeted_session(action: &SessionAction) -> Option<&str> {
    match action {
        SessionAction::List | SessionAction::Start { .. } | SessionAction::Resume { .. } => None,
        SessionAction::Info { session }
        | SessionAction::Show { session }
        | SessionAction::Read { session, .. }
        | SessionAction::Keys { session, .. }
        | SessionAction::Wait { session, .. }
        | SessionAction::Run { session, .. }
        | SessionAction::Attach { session }
        | SessionAction::Message { session, .. }
        | SessionAction::Agent { session, .. }
        | SessionAction::Input { session, .. }
        | SessionAction::File { session, .. }
        | SessionAction::Rename { session, .. }
        | SessionAction::Close { session }
        | SessionAction::Interrupt { session }
        | SessionAction::Share { session, .. }
        | SessionAction::Unshare { session, .. }
        | SessionAction::Leave { session } => Some(session),
    }
}

async fn list_sessions(action: &Action, client: &mut local_host::Client, context: &mut Context) {
    if context.user.is_none() {
        return;
    }
    let needs_refresh = match action {
        Action::Status | Action::Session(SessionAction::List) => true,
        Action::Session(session_action) => targeted_session(session_action)
            .is_some_and(|target| context.session_id(target).is_err()),
        _ => false,
    };
    if needs_refresh {
        drop(
            tokio::time::timeout(
                Duration::from_secs(5),
                request(client, context, json!({"type":"session.list"}), false),
            )
            .await,
        );
    }
}

async fn friends(client: &mut local_host::Client, context: &mut Context) -> Result<Vec<Value>> {
    request(client, context, json!({"type":"friends.refresh"}), true).await?;
    Ok(context.friends.clone())
}

async fn projects(client: &mut local_host::Client, context: &mut Context) -> Result<Value> {
    request(client, context, json!({"type":"project.list"}), true).await?;
    context
        .latest
        .get("projects.snapshot")
        .cloned()
        .ok_or_else(|| Error::Other("Kodosi did not list the projects.".into()))
}

fn friend_id(friends: &[Value], reference: &str) -> Result<String> {
    let name = reference.trim_start_matches('@');
    let matches = friends
        .iter()
        .filter(|friend| {
            friend["userId"] == reference
                || friend["handle"]
                    .as_str()
                    .is_some_and(|handle| handle.eq_ignore_ascii_case(name))
        })
        .filter_map(|friend| friend["userId"].as_str())
        .collect::<Vec<_>>();
    only(&matches, "friend", reference, "kodosi friends list").map(str::to_owned)
}

fn project_id(snapshot: &Value, reference: &str) -> Result<String> {
    let projects = snapshot["projects"].as_array().into_iter().flatten();
    let matches = referred(projects, ("id", "name"), reference);
    only(&matches, "project", reference, "kodosi project list").map(str::to_owned)
}

fn referred<'a>(
    entries: impl IntoIterator<Item = &'a Value>,
    (id, name): (&str, &str),
    reference: &str,
) -> Vec<&'a str> {
    let entries = entries.into_iter().filter_map(|entry| {
        Some((
            entry[id].as_str()?,
            entry[name].as_str().unwrap_or_default(),
        ))
    });
    crate::protocol::referred(reference, entries)
}

fn only<'a>(matches: &[&'a str], kind: &str, reference: &str, list: &str) -> Result<&'a str> {
    match matches {
        [one] => Ok(one),
        [] => Err(Error::Invalid(format!(
            "No {kind} matches \"{reference}\". Run `{list}`."
        ))),
        _ => Err(Error::Invalid(format!(
            "More than one {kind} matches \"{reference}\". Use the ID from `{list}`."
        ))),
    }
}

async fn device_command(
    action: DeviceAction,
    client: &mut local_host::Client,
    context: &mut Context,
) -> Result<Value> {
    Ok(match action {
        DeviceAction::List => json!({"type":"devices.refresh"}),
        DeviceAction::Link { code } => json!({"type":"devices.link.startSelf","code":code}),
        DeviceAction::Add => json!({"type":"devices.link.offer"}),
        DeviceAction::CancelLink => json!({"type":"devices.link.cancelSelf"}),
        DeviceAction::Approve { code } => json!({"type":"devices.link.approve","code":code}),
        DeviceAction::Revoke { device } => {
            let id = device_id(client, context, &device, "device").await?;
            json!({"type":"devices.revoke","deviceId":id})
        }
        DeviceAction::Sleep { computer } => {
            let computer = computer_id(client, context, &computer).await?;
            if let Some(warning) = sleep_warning(context, computer.as_deref()) {
                drop(writeln!(io::stderr().lock(), "{warning}"));
            }
            json!({"type":"power.sleep","computer":computer})
        }
        DeviceAction::Wake { computer } => {
            let id = device_id(client, context, &computer, "computer").await?;
            json!({"type":"power.wake","deviceId":id})
        }
        DeviceAction::CheckWake { computer } => {
            let id = device_id(client, context, &computer, "computer").await?;
            json!({"type":"power.test","deviceId":id})
        }
        DeviceAction::KeepAwake { when, computer } => {
            let computer = match computer {
                Some(reference) => computer_id(client, context, &reference).await?,
                None => None,
            };
            json!({"type":"power.keepAwake","keepAwake":when.as_deref().unwrap_or("agents"),"computer":computer})
        }
        DeviceAction::Reset => json!({"type":"devices.reset"}),
        DeviceAction::ResetStop => {
            json!({"type":"devices.reset.cancel","resetId":reset_id(client, context).await?})
        }
        DeviceAction::RecoveryKey => json!({"type":"devices.recovery.create"}),
        DeviceAction::Recover => json!({"type":"devices.recovery.use","key":recovery_key()?}),
    })
}

fn recovery_key() -> Result<String> {
    if io::stdin().is_terminal() {
        let mut prompt = io::stderr().lock();
        write!(prompt, "Recovery key: ")?;
        prompt.flush()?;
    }
    let mut key = String::new();
    io::stdin().read_line(&mut key)?;
    Ok(key.trim().to_owned())
}

struct IdleWatch {
    enabled: bool,
    since: Option<tokio::time::Instant>,
}
impl IdleWatch {
    const GRACE: Duration = Duration::from_secs(30);
    const fn new(enabled: bool) -> Self {
        Self {
            enabled,
            since: None,
        }
    }
    fn deadline(
        &mut self,
        local_sessions: usize,
        clients: usize,
        now: tokio::time::Instant,
    ) -> Option<tokio::time::Instant> {
        if !self.enabled || local_sessions > 0 || clients > 0 {
            self.since = None;
            return None;
        }
        Some(*self.since.get_or_insert(now) + Self::GRACE)
    }
}

async fn run_host(config: Config, json_output: bool) -> Result<()> {
    let mut idle = IdleWatch::new(config.host == HostKind::Background);
    let mut end = kodosi_os::process::EndRequest::new()?;
    crate::diagnostics::install(&config.data_root, crate::diagnostics::Role::Host);
    let runtime = crate::start(config).await?;
    let result = async {
        let mut events = runtime.subscribe_events();
        let mut clients = runtime.local_clients();
        let mut local_sessions = local_host::local_sessions(&runtime.snapshot().await?);
        loop {
            let deadline = idle.deadline(local_sessions, *clients.borrow(), tokio::time::Instant::now());
            tokio::select! {
                result=tokio::signal::ctrl_c()=>{result?;break;}
                ()=end.received()=>break,
                ()=runtime.stopped()=>break,
                ()=async{match deadline{Some(at)=>tokio::time::sleep_until(at).await,None=>std::future::pending().await}}=>break,
                changed=clients.changed()=>{if changed.is_err(){break;}}
                event=events.recv()=>match event{
                    Ok(event)=>{
                        if let EventBody::SessionsSnapshot{sessions}=&event.event{
                            local_sessions=sessions.iter().filter(|session|session.kind==SessionKind::Local).count();
                        }
                        if json_output && event.recipient.is_none(){print_json(&event)?;}
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>{
                        local_sessions=local_host::local_sessions(&runtime.snapshot().await?);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed)=>break,
                }
            }
        }
        Ok(())
    }
    .await;
    runtime.shutdown().await;
    drop(runtime);
    result
}

async fn attach_with_demand(
    root: &Path,
    session: Uuid,
    client: &mut local_host::Client,
) -> Result<()> {
    let attached = terminal::attach(root, session);
    tokio::pin!(attached);
    loop {
        tokio::select! {
            result = &mut attached => return result,
            event = client.next() => { event?; }
        }
    }
}

fn friend_command(action: FriendAction, request: &str) -> Value {
    match action {
        FriendAction::List => json!({"type":"friends.refresh"}),
        FriendAction::Add { username } => {
            json!({"type":"friends.befriend","requestId":request,"username":username})
        }
        FriendAction::Accept { username } => {
            json!({"type":"friends.request.accept","username":username})
        }
        FriendAction::Reject { username } => {
            json!({"type":"friends.request.reject","username":username})
        }
        FriendAction::Cancel { username } => {
            json!({"type":"friends.request.cancel","username":username})
        }
        FriendAction::Remove { username } => {
            json!({"type":"friends.remove","username":username})
        }
        FriendAction::Block { username } => {
            json!({"type":"friends.block","username":username})
        }
        FriendAction::Unblock { username } => {
            json!({"type":"friends.unblock","username":username})
        }
        FriendAction::Invite => json!({"type":"friends.invite"}),
        FriendAction::Verify { username, invite } => {
            json!({"type":"friends.verify","username":username,"invite":invite})
        }
        FriendAction::Trust { username } => {
            json!({"type":"friends.identity.trust","username":username})
        }
    }
}

fn agent_name(agent: &str) -> Result<&'static str> {
    crate::agents::Agent::named(agent)
        .map(crate::agents::Agent::name)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "Kodosi knows these agents: {}.",
                crate::agents::Agent::ALL
                    .map(crate::agents::Agent::name)
                    .join(", ")
            ))
        })
}

fn agent_start(
    agent: &str,
    account: Option<&str>,
    [model, effort, context]: [Option<&str>; 3],
    permissions: Option<Permissions>,
    output: Option<Output>,
    [fast, chat]: [Option<bool>; 2],
) -> Result<Value> {
    Ok(
        json!({"agent":agent_name(agent)?,"account":account,"model":model,"effort":effort,"context":context,"permissions":permissions,"output":output,"fast":fast,"chat":chat}),
    )
}

fn on_off() -> impl clap::builder::TypedValueParser<Value = bool> {
    use clap::builder::TypedValueParser as _;
    clap::builder::PossibleValuesParser::new(["on", "off"]).map(|value| value == "on")
}

fn provider_command(action: ProviderAction, request: &str) -> Result<Value> {
    Ok(match action {
        ProviderAction::Inspect {
            provider,
            directory,
        } => {
            json!({"type":"provider.inspect","requestId":request,"provider":provider,"workingDirectory":path(directory)?})
        }
        ProviderAction::History {
            provider,
            directory,
        } => {
            json!({"type":"provider.discoverConversations","requestId":request,"provider":provider,"workingDirectory":path(Some(directory))?})
        }
        ProviderAction::Read {
            provider,
            conversation,
            directory,
        } => {
            json!({"type":"provider.readConversation","requestId":request,"provider":provider,"nativeConversationId":conversation,"workingDirectory":path(Some(directory))?})
        }
    })
}

fn output(value: &impl serde::Serialize, json_output: bool, text: &str) -> Result<()> {
    if json_output {
        print_json(value)
    } else {
        print_text(text)
    }
}
fn print_text(text: &str) -> Result<()> {
    let mut output = io::stdout().lock();
    output.write_all(text.as_bytes())?;
    output.write_all(b"\n")?;
    Ok(())
}
fn print_json(value: &impl serde::Serialize) -> Result<()> {
    let mut output = io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, value)?;
    output.write_all(b"\n")?;
    Ok(())
}
fn start_defaults(
    name: Option<String>,
    directory: Option<PathBuf>,
    branch: Option<&str>,
) -> (String, Option<PathBuf>) {
    (
        name.or_else(|| branch.map(str::to_owned))
            .unwrap_or_default(),
        directory.or_else(|| branch.map(|_| PathBuf::from("."))),
    )
}
fn path(value: Option<PathBuf>) -> Result<Option<String>> {
    value
        .map(|path| {
            kodosi_os::fs::canonicalize(&path).and_then(|p| {
                p.into_string()
                    .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path is not UTF-8"))
            })
        })
        .transpose()
        .map_err(Into::into)
}
struct Context {
    user: Option<String>,
    epoch: u64,
    sessions: Vec<Value>,
    account: Option<Value>,
    restoring: Option<Value>,
    friends: Vec<Value>,
    latest: BTreeMap<String, Value>,
    contents: BTreeMap<String, Value>,
    waited: HashSet<String>,
}
impl Context {
    fn names(&self) -> HashSet<&str> {
        self.sessions
            .iter()
            .filter_map(|session| session["name"].as_str())
            .collect()
    }
    fn from_events(events: &[Value]) -> Self {
        let mut value = Self {
            user: None,
            epoch: 0,
            sessions: vec![],
            account: None,
            restoring: None,
            friends: vec![],
            latest: BTreeMap::new(),
            contents: BTreeMap::new(),
            waited: HashSet::new(),
        };
        for event in events {
            value.observe(event);
        }
        value
    }
    fn observe(&mut self, event: &Value) -> bool {
        if let Some(epoch) = event.get("accountEpoch").and_then(Value::as_u64) {
            if epoch < self.epoch {
                return false;
            }
            if epoch > self.epoch {
                self.sessions.clear();
                self.friends.clear();
                self.account = None;
                self.restoring = None;
                self.latest.clear();
                self.contents.clear();
            }
            self.epoch = epoch;
            self.user = event
                .get("accountUserId")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        let kind = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if event.get("requestId").is_none() {
            self.latest.insert(kind.to_owned(), event.clone());
        }
        match event.get("type").and_then(Value::as_str) {
            Some("project.snapshot") => {
                if let Some(project) = event["content"]["projectId"].as_str() {
                    self.contents
                        .insert(project.to_owned(), event["content"].clone());
                }
            }
            Some("sessions.snapshot") => {
                self.sessions = event["sessions"].as_array().cloned().unwrap_or_default();
            }
            Some("friends.snapshot") => {
                self.friends = event["friends"].as_array().cloned().unwrap_or_default();
            }
            Some("auth.ready") => {
                self.account = Some(event.clone());
                self.restoring = None;
            }
            Some("auth.required") => {
                self.account = None;
                self.restoring = None;
            }
            Some("auth.restoring") => {
                self.restoring = Some(event.clone());
            }
            _ => {}
        }
        true
    }
    fn session_id(&self, reference: &str) -> Result<Uuid> {
        let matches = referred(&self.sessions, ("id", "name"), reference);
        let id = only(&matches, "session", reference, "kodosi session list")?;
        Uuid::parse_str(id).map_err(|_| Error::Stale)
    }
    fn session(&self, id: Uuid) -> Result<&Value> {
        let id = id.to_string();
        self.sessions
            .iter()
            .find(|s| s.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .ok_or(Error::NotFound)
    }
    fn incarnation(&self, id: Uuid) -> Result<String> {
        self.session(id)?
            .get("incarnationId")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or(Error::Stale)
    }
    fn envelope(&self, mut command: Value) -> Result<Value> {
        let value = command
            .as_object_mut()
            .ok_or_else(|| Error::Invalid("command must be object".into()))?;
        value.insert("accountUserId".into(), json!(self.user));
        value.insert("accountEpoch".into(), json!(self.epoch));
        Ok(command)
    }
}
async fn wait_answer(
    client: &mut local_host::Client,
    context: &mut Context,
    operation: &str,
    request_id: &str,
    json_output: bool,
) -> Result<Value> {
    let mut deadline = tokio::time::Instant::now() + crate::protocol::answer_time(operation);
    loop {
        let frame = tokio::time::timeout_at(deadline, client.next())
            .await
            .map_err(|_| {
                Error::Other(
                    "No answer arrived in time, and Kodosi did not send the command again.".into(),
                )
            })??;
        if frame.get("kind").and_then(Value::as_str) == Some("rejected")
            && frame.get("requestId").and_then(Value::as_str) == Some(request_id)
        {
            return Err(Error::Other(
                frame["message"]
                    .as_str()
                    .unwrap_or("command rejected")
                    .to_owned(),
            ));
        }
        let Some(event) = frame.get("event") else {
            continue;
        };
        if !context.observe(event) {
            continue;
        }
        if let Some(answer) = crate::protocol::answer(event, request_id) {
            return answer.map_err(Error::Other);
        }
        if event.get("requestId").and_then(Value::as_str) != Some(request_id) {
            continue;
        }
        match event.get("type").and_then(Value::as_str) {
            Some("auth.device_code") if !json_output => writeln!(
                io::stdout().lock(),
                "Open {} and enter {}",
                event["verificationUri"].as_str().unwrap_or_default(),
                event["userCode"].as_str().unwrap_or_default()
            )?,
            Some("auth.deletion_pending") if !json_output => writeln!(
                io::stdout().lock(),
                "Open {} and confirm the deletion",
                event["confirmationUri"].as_str().unwrap_or_default()
            )?,
            Some("sharing.waiting") => {
                context.waited.insert(request_id.to_owned());
                deadline = tokio::time::Instant::now()
                    + crate::protocol::APPROVAL_WAIT
                    + crate::protocol::answer_time(operation);
                if json_output {
                    print_json(event)?;
                } else {
                    writeln!(
                        io::stdout().lock(),
                        "{}",
                        event["message"].as_str().unwrap_or_default()
                    )?;
                }
            }
            _ if json_output => print_json(event)?,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum WaitState {
    Working,
    Waiting,
    Done,
    Failed,
    Prompt,
    Closed,
}

impl WaitState {
    const fn name(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Prompt => "prompt",
            Self::Closed => "closed",
        }
    }

    fn reached(self, entry: Option<&Value>) -> bool {
        let Some(entry) = entry else {
            return matches!(self, Self::Closed);
        };
        let waiting = entry["waiting"].as_str();
        match self {
            Self::Working => entry["working"] == true,
            Self::Waiting => waiting == Some("blocked"),
            Self::Done => waiting == Some("done"),
            Self::Failed => waiting == Some("error"),
            Self::Prompt => entry["prompt"] == true,
            Self::Closed => false,
        }
    }
}

fn wait_outcome(until: &[WaitState], entry: Option<&Value>) -> Option<Result<WaitState>> {
    if let Some(state) = until.iter().find(|state| state.reached(entry)) {
        return Some(Ok(*state));
    }
    let closed = || Some("The session closed.".to_owned());
    let failure = entry.map_or_else(closed, render::offline)?;
    Some(Err(Error::Other(failure)))
}

async fn wait_for(
    client: &mut local_host::Client,
    context: &mut Context,
    session: Uuid,
    until: &[WaitState],
    seconds: u64,
    json_output: bool,
) -> Result<()> {
    let id = session.to_string();
    let reached = tokio::time::timeout(Duration::from_secs(seconds), async {
        let mut listed = true;
        loop {
            let entry = context
                .sessions
                .iter()
                .find(|entry| entry["id"] == id.as_str());
            if (listed || entry.is_some())
                && let Some(outcome) = wait_outcome(until, entry)
            {
                return outcome.map(|state| (state, entry.cloned().unwrap_or_default()));
            }
            let frame = client.next().await?;
            if let Some(event) = frame.get("event")
                && context.observe(event)
            {
                listed = event["type"] == "sessions.snapshot";
            }
        }
    })
    .await
    .map_err(|_| Error::Other("The session did not reach that state in time.".into()))?;
    let (state, entry) = reached?;
    let reached = json!({"state":state.name(),"session":entry});
    output(&reached, json_output, state.name())
}

fn print_status(context: &Context, json_output: bool, text: fn(&Context) -> String) -> Result<()> {
    let status = json!({"accountUserId":context.user,"accountEpoch":context.epoch,"sessions":context.sessions});
    output(&status, json_output, &text(context))
}

async fn stop_host(config: &Config, force: bool, json_output: bool) -> Result<()> {
    local_host::stop_other_host(&config.data_root, force, false).await?;
    output(
        &json!({"stopped":true}),
        json_output,
        "The Kodosi host stopped.",
    )
}

fn key_text(key: &str) -> Result<String> {
    let named = match key.to_ascii_lowercase().as_str() {
        "enter" | "return" => "\r",
        "tab" => "\t",
        "escape" | "esc" => "\u{1b}",
        "backspace" => "\u{7f}",
        "delete" => "\u{1b}[3~",
        "up" => "\u{1b}[A",
        "down" => "\u{1b}[B",
        "right" => "\u{1b}[C",
        "left" => "\u{1b}[D",
        "home" => "\u{1b}[H",
        "end" => "\u{1b}[F",
        "pageup" => "\u{1b}[5~",
        "pagedown" => "\u{1b}[6~",
        "space" => " ",
        control => {
            return control
                .strip_prefix("ctrl-")
                .and_then(|letter| {
                    let [letter] = letter.as_bytes() else {
                        return None;
                    };
                    letter
                        .is_ascii_lowercase()
                        .then(|| char::from(letter - b'a' + 1).to_string())
                })
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "Unknown key {key}. Use enter, tab, escape, backspace, delete, up, down, left, right, home, end, pageup, pagedown, space or ctrl- and a letter."
                    ))
                });
        }
    };
    Ok(named.to_owned())
}

async fn paste_files(
    client: &mut local_host::Client,
    context: &mut Context,
    session: Uuid,
    files: &[PathBuf],
    json_output: bool,
) -> Result<()> {
    let paths = files
        .iter()
        .map(std::path::absolute)
        .collect::<io::Result<Vec<_>>>()?;
    open_remote(client, context, session).await?;
    let command = json!({"type":"session.files","sessionId":session,
        "expectedRuntimeIncarnationId":context.incarnation(session)?,"paths":paths});
    let answer = request(client, context, command, json_output).await?;
    if context.session(session)?["kind"] != "remote" {
        return output(
            &answer,
            json_output,
            "Kodosi pasted the paths of the files.",
        );
    }
    let mut waiting = paths
        .iter()
        .map(|path| crate::terminal::name_of(path))
        .collect::<Vec<_>>();
    let mut arrived = Vec::with_capacity(paths.len());
    tokio::time::timeout(Duration::from_mins(10), async {
        while !waiting.is_empty() {
            let frame = client.next().await?;
            let Some(event) = frame.get("event").filter(|event| context.observe(event)) else {
                continue;
            };
            if event["type"] != "session.file"
                || event["sessionId"] != session.to_string().as_str()
                || event["state"] == "sending"
            {
                continue;
            }
            if let Some(at) = waiting
                .iter()
                .position(|name| event["name"] == name.as_str())
            {
                waiting.swap_remove(at);
                arrived.push(event.clone());
            }
        }
        Ok::<_, Error>(())
    })
    .await
    .map_err(|_| Error::Other("The files did not arrive in 10 minutes.".to_owned()))??;
    if let Some(failed) = arrived.iter().find(|event| event["state"] == "failed") {
        return Err(Error::Other(
            failed["message"]
                .as_str()
                .unwrap_or("A file did not arrive.")
                .to_owned(),
        ));
    }
    output(
        &Value::Array(arrived),
        json_output,
        "The files arrived, and Kodosi pasted their paths.",
    )
}

async fn open_remote(
    client: &mut local_host::Client,
    context: &mut Context,
    session: Uuid,
) -> Result<()> {
    if context
        .session(session)?
        .get("kind")
        .and_then(Value::as_str)
        != Some("remote")
    {
        return Ok(());
    }
    request(
        client,
        context,
        json!({"type":"session.openRemote","requestId":Uuid::now_v7().to_string(),"sessionId":session}),
        false,
    )
    .await
    .map(drop)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_that_start_kodosi_s_own_programs_reach_them_and_are_never_offered_for_a_typo() {
        let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(is_invocation(&words(&[
            "/Applications/Kodosi.app/Contents/MacOS/Kodosi",
            "internal-host"
        ])));
        for typo in [
            "terminal",
            "internal",
            "internal-hos",
            "agy-context",
            "title",
        ] {
            let Err(refusal) = Arguments::try_parse_from(words(&["kodosi", typo])) else {
                panic!("{typo} is a command");
            };
            let refusal = refusal.to_string();
            for internal in ["internal-host", "internal-title", "internal-agy-context"] {
                assert!(!refusal.contains(internal), "{typo}: {refusal}");
            }
        }
    }

    #[test]
    fn every_command_in_a_skill_or_guide_is_a_command_of_this_cli() {
        let words = |command: &str| {
            let mut words = vec![String::new()];
            let mut quoted = false;
            for letter in command.chars() {
                match letter {
                    '"' => quoted = !quoted,
                    letter if letter.is_whitespace() && !quoted => words.push(String::new()),
                    letter => words.last_mut().unwrap().push(letter),
                }
            }
            words
                .into_iter()
                .filter(|word| !word.is_empty() && !word.starts_with('['))
                .map(|word| match word.as_str() {
                    "<sequence>" | "<issue-number>" => "1".to_owned(),
                    "<conversation>" => Uuid::nil().to_string(),
                    word if word.starts_with('<') => "x".to_owned(),
                    word => word.to_owned(),
                })
                .collect::<Vec<_>>()
        };
        for document in [
            include_str!("../../skills/kodosi-dosi/INSTRUCTIONS.md"),
            include_str!("../../skills/kodosi-dosi/SKILL.md"),
            include_str!("../../skills/kodosi-dosi/skills/kodosi-call-notes/SKILL.md"),
            include_str!("../../skills/kodosi-dosi/skills/kodosi-end-of-day/SKILL.md"),
            include_str!("../../skills/kodosi-dosi/skills/kodosi-hand-off/SKILL.md"),
            include_str!("../../skills/kodosi-dosi/skills/kodosi-morning-brief/SKILL.md"),
            include_str!("../../skills/kodosi-dosi/skills/kodosi-review-session/SKILL.md"),
            include_str!("../../skills/kodosi-dosi/skills/kodosi-tidy-up/SKILL.md"),
            include_str!("../../skills/kodosi/SKILL.md"),
            include_str!("../../skills/kodosi-canvas/SKILL.md"),
            include_str!("../../skills/kodosi-documents/SKILL.md"),
            include_str!("../../../README.md"),
            include_str!("../../../docs/GETTING_STARTED.md"),
            include_str!("../../../docs/ARCHITECTURE.md"),
        ] {
            let commands = document.split('`').skip(1).step_by(2);
            for command in commands.filter(|code| code.starts_with("kodosi ")) {
                assert!(
                    Arguments::try_parse_from(words(command)).is_ok(),
                    "{command}"
                );
            }
        }
    }
}
