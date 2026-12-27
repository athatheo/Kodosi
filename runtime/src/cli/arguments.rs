//! The commands and their options, as a person or an agent types them.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use uuid::Uuid;

use super::{canvas, desktop, ide, meeting, projects};
use crate::{
    agents::{Output, Permissions},
    provider::Provider,
};

#[derive(Parser)]
#[command(
    name = "kodosi",
    version = crate::PRODUCT_VERSION,
    about = "Shared sessions and projects for people and their coding agents."
)]
pub(super) struct Arguments {
    /// Print JSON.
    #[arg(long, global = true)]
    pub(super) json: bool,
    #[command(subcommand)]
    pub(super) command: Action,
}

#[derive(Subcommand)]
pub(super) enum Action {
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
    #[command(
        subcommand,
        about = "Transcribe a meeting on this Mac into this session's canvas."
    )]
    Meeting(meeting::Action),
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
        about = "Read the saved conversations of Claude Code, Codex and Copilot CLI."
    )]
    Provider(ProviderAction),
    #[command(
        about = "Print the skill that lets an agent work with the people and agents in Kodosi, or another part of it."
    )]
    Skill {
        /// context: the short note for an agent; canvas: show files, URLs, or a remote desktop and use the shared browser; desktop: operate local or remote app windows; documents: co-edit files; meeting: record a call or meeting and write notes; drawing: sketch in Notes; pencil: the drawing module; page: the canvas page template.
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
    /// Show a place in the IDE when the user asks to see it. Agents learn of it from the IDE
    /// manual, which they have only while this computer shows Code, so the help leaves it out.
    #[command(subcommand, hide = true)]
    Ide(ide::Action),
    /// Find and operate native apps on the session host or another computer.
    #[command(subcommand)]
    Desktop(desktop::Action),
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

pub(super) const SESSION: &str =
    "The session: its name, its ID or the end of its ID that `kodosi session list` shows";
const PERMISSIONS: &str = "How the agent asks before it acts: ask; auto, where the agent's own safety check decides and asks for the rest; or unrestricted, which never asks. It starts with your last choice, else auto for Antigravity CLI, unrestricted for the other agents that have it, and ask for the rest";
const LIVE_PERMISSIONS: &str = "How the agent asks before it acts: ask, auto or unrestricted, as far as the agent can change it while it runs";
const OUTPUT: &str = "How much of its work the agent shows: quiet, standard or detailed for Claude Code, Codex and Antigravity CLI, and quiet or standard for Copilot CLI. It starts with your last choice, else quiet";
const FAST: &str = "Fast mode of Claude Code and Codex: on for faster answers that cost more, or off. Each start is off unless you turn it on";
const CONTEXT: &str = "The model's context window, for Copilot CLI: default, or long_context for a longer one, which costs more with most models. `kodosi agent models copilot` shows each model's windows. An empty value starts with Copilot's own choice";
const LIVE_CONTEXT: &str = "The model's context window, as `kodosi agent models copilot` shows it, for Copilot CLI through its chat";
const CHAT: &str = "Open in chat (on) or the terminal (off) for this launch only. Claude Code, Codex and Copilot CLI open in chat by default unless you chose the terminal. On macOS and Linux, Antigravity CLI also defaults to chat, which uses a separate conversation";
const LIVE_FAST: &str =
    "Fast mode of Claude Code and Codex: on for faster answers that cost more, or off";

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum SkillTopic {
    Context,
    Canvas,
    #[value(hide = true)]
    Ide,
    Desktop,
    Documents,
    Meeting,
    Drawing,
    Pencil,
    Page,
}

#[derive(Subcommand)]
pub(super) enum DosiAction {
    /// Print the skill that lets an agent act as Dosi, which sees your sessions and projects and acts on them.
    Skill,
    /// Tell Dosi something and print what it says and does until it answers.
    Say {
        #[arg(default_value = "")]
        text: String,
        /// Attach a file to this message. Repeat for more files.
        #[arg(long = "file")]
        files: Vec<PathBuf>,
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
    /// Find earlier words of the person and of Dosi in this conversation: the newest that have every word.
    Search { words: String },
    /// Read a message found by `dosi search` and the nearby messages, oldest first.
    Read { id: Uuid },
}

#[derive(Subcommand)]
pub(super) enum HostAction {
    /// Stop the host that runs in the background. It refuses while sessions run, unless --force ends them.
    Stop {
        /// End the sessions that run, then stop.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
pub(super) enum SessionAction {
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
    Start(Box<StartOptions>),
    /// Start an agent in a session that waits at its shell prompt.
    Run {
        #[arg(help = SESSION)]
        session: String,
        /// The agent, for example claude or codex. It starts with your last choice of account, model, effort, context window, permissions and output.
        #[arg(long)]
        agent: String,
        #[command(flatten)]
        choices: AgentChoices,
    },
    /// Start a session that resumes a saved conversation of Claude Code, Codex or Copilot CLI.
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

#[derive(clap::Args)]
pub(super) struct StartOptions {
    /// The name of the session. The default is the name of the new branch, or two words that
    /// no other session has, as in the apps.
    #[arg(long)]
    pub(super) name: Option<String>,
    /// The folder to start in. The default is your home folder.
    #[arg(long)]
    pub(super) directory: Option<PathBuf>,
    /// Start the session on another computer of yours, by the name that `kodosi devices list` shows. There, a relative --directory, or one that starts with ~ in quotes, is in your home.
    #[arg(long)]
    pub(super) computer: Option<String>,
    /// Start the session in this project, by its name or ID.
    #[arg(long = "project", value_name = "PROJECT")]
    pub(super) project: Option<String>,
    /// Make a new branch of the repository in --directory (or the current folder), with its own folder, and start the session there.
    #[arg(long)]
    pub(super) branch: Option<String>,
    /// Start an agent in the session, for example claude or codex, with your last choice of account, model, effort, context window, permissions and output.
    #[arg(long)]
    pub(super) agent: Option<String>,
    #[command(flatten)]
    pub(super) choices: AgentChoices,
    /// The agent's first prompt.
    #[arg(long, requires = "agent")]
    pub(super) prompt: Option<String>,
}

#[derive(clap::Args)]
pub(super) struct AgentChoices {
    /// The agent's account, by the name that `kodosi agent list` shows.
    #[arg(long, requires = "agent")]
    pub(super) account: Option<String>,
    /// The agent's model, by the ID that `kodosi agent models` shows. An empty value starts without a model.
    #[arg(long, requires = "agent")]
    pub(super) model: Option<String>,
    /// The agent's effort. An empty value starts without one.
    #[arg(long, requires = "agent")]
    pub(super) effort: Option<String>,
    #[arg(long, requires = "agent", help = CONTEXT)]
    pub(super) context: Option<String>,
    #[arg(long, requires = "agent", help = PERMISSIONS)]
    pub(super) permissions: Option<Permissions>,
    #[arg(long, requires = "agent", help = OUTPUT)]
    pub(super) output: Option<Output>,
    #[arg(long, requires = "agent", help = FAST, value_parser = on_off())]
    pub(super) fast: Option<bool>,
    #[arg(long, requires = "agent", help = CHAT, value_parser = on_off())]
    pub(super) chat: Option<bool>,
}

#[derive(Subcommand)]
pub(super) enum AgentAction {
    /// List the agents, their accounts and your last choice.
    List,
    /// List the models and efforts of an agent.
    Models { agent: String },
    /// Show how much of the plan limits each signed-in account has used, and when each limit resets.
    Usage,
}

#[derive(Subcommand)]
pub(super) enum AuthAction {
    /// Sign in. Sessions on this computer work without an account.
    Login,
    /// Sign out. This ends the sharing of the sessions of this computer.
    Logout,
    /// Delete this account and its devices, friends, shared sessions and projects on the server.
    DeleteAccount,
}

#[derive(Subcommand)]
pub(super) enum DeviceAction {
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
pub(super) enum FriendAction {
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
pub(super) enum ProviderAction {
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
        /// Continue from nextCursor in the previous page.
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Print a saved conversation.
    Read {
        provider: Provider,
        conversation: Uuid,
        directory: PathBuf,
        /// Read the earlier page that ends at nextBefore.
        #[arg(long)]
        before: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum WaitState {
    Working,
    Waiting,
    Done,
    Failed,
    Prompt,
    Closed,
}

fn on_off() -> impl clap::builder::TypedValueParser<Value = bool> {
    use clap::builder::TypedValueParser as _;
    clap::builder::PossibleValuesParser::new(["on", "off"]).map(|value| value == "on")
}
