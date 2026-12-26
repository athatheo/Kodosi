//! What a computer knows about each agent. A new agent is one more file here, beside its names in
//! `Agent` and what it lets change while it runs in `AgentLive`.

use std::{future::ready, io, path::Path};

use futures_util::future::BoxFuture;
use reqwest::Client;

use super::{
    CONTEXT_VARIABLE, Front, Launcher, Notes, as_shell_word,
    manage::{Current, is_higher, version_in},
    models::Cli,
    running::last_value,
    server::Process,
    shell_word,
};
use crate::{
    agents::{Agent, AgentModels, AgentPick, Output, Permissions, UsageLimit, live::AgentSettings},
    text::Text,
};

mod antigravity;
mod claude;
mod codex;
pub(super) mod copilot;
mod cursor;
mod opencode;

pub(crate) use antigravity::{
    GroupedPlan, OwnTitle, antigravity_plan, antigravity_status, antigravity_title_command,
};
pub(crate) use claude::claude_limits;
pub(crate) use codex::{codex_instructions, codex_limits};
pub(crate) use copilot::copilot_limits;

pub(crate) struct Known {
    /// The folder of its account in the person's home, and the variable that names another one.
    pub home: Option<(&'static str, &'static str)>,
    /// The files that tell the folder of an account from any other.
    pub(super) account_files: &'static [&'static str],
    /// Who is signed in, by the person's home and the folder of the account.
    pub(super) identity: fn(&Path, &Path) -> Option<String>,

    /// The line that installs it.
    pub(super) install: &'static str,
    /// The variable that makes this line install into ~/.local.
    pub(super) install_folder: Option<&'static str>,
    pub(super) brew: Option<&'static str>,
    pub(super) winget: Option<&'static str>,
    pub(super) package: Option<Package>,
    /// The word with which it updates itself. Without one it is installed again.
    pub(super) update: Option<&'static str>,
    /// What says its newest version, where `version_in` finds it.
    pub(super) newest: for<'a> fn(&'a Client, &'a Current) -> BoxFuture<'a, Option<String>>,
    pub(super) version_in: fn(&str) -> Option<String>,
    pub(super) is_newer: fn(&str, &str) -> bool,

    pub(super) prompt_flag: Option<&'static str>,
    pub(super) model_flag: &'static str,
    /// The flag of the effort, and what stands before the effort in the word after it.
    pub(super) effort_flag: Option<(&'static str, &'static str)>,
    pub(super) context_flag: Option<&'static str>,
    /// The flag of the conversation's name, and the letters that a name cannot have.
    pub(super) name_flag: Option<(&'static str, &'static [char])>,
    pub(super) permissions: Mode<Permissions>,
    pub(super) usual_permissions: Permissions,
    pub(super) output: Mode<Output>,
    pub(super) fast: Mode<bool>,
    /// The words that it always starts with.
    pub(super) always: &'static [&'static str],
    pub(super) model_line: Option<ModelLine>,

    /// What stands before the conversation that it comes back to. After a `=` both are one word.
    pub(super) resume: Option<&'static str>,
    /// That word alone lets the person choose one of its conversations.
    pub(super) lists_conversations: bool,
    /// The flags with which its words say where it starts: with a value, and alone.
    pub(super) starts_at: [&'static [&'static str]; 2],
    /// The conversation that a running one shows, as far as its files tell, by the folder of its
    /// account.
    pub(super) shown: fn(&Path, &Front, &Notes) -> Option<String>,
    pub(super) background: Option<Background>,
    /// Whether it wrote this conversation down, by the folder of its account. Some do so only with the
    /// first message, and cannot come back to it before.
    pub(super) keeps: fn(&Path, &str) -> bool,
    /// Whether it knows the permissions of a conversation by itself.
    pub(super) keeps_permissions: fn(&Notes) -> bool,

    pub(super) chat: Chat,
    /// Why its chat cannot open, by the folder of its account.
    pub chat_note: fn(&Path) -> Option<Text>,
    /// The questions on its screen that a typed line would answer.
    pub questions: &'static [&'static str],
    /// Its chat takes a new model, effort or permission also while it works or asks something.
    pub changes_any_time: bool,
    /// The model of the menu that its chat names so.
    pub(super) model_named: fn(&str) -> Option<&str>,
    /// What a person calls a model whose whole id the menu does not have.
    pub(super) model_called: fn(&str) -> Option<String>,
    /// The variable that tells a running one with Kodosi's note, when it has no account to show.
    pub(super) note_variable: &'static str,
    /// The words that show it the note of Kodosi.
    pub(super) note_words: fn(&Notes) -> Vec<String>,
    /// Its command with that note, when such words are not enough.
    pub(super) noted: fn(&str, &Notes) -> Option<String>,
    /// Whether a running one, by its words and the variable that it shows, lacks that note.
    pub(super) lacks_note: fn(&[String], Option<&str>, &Notes) -> bool,
    /// Puts into its own folders what it needs, before it starts with this account in this folder.
    pub(super) prepare: fn(&Launcher, Option<&Path>, Option<&Path>) -> io::Result<()>,

    pub(super) models: for<'a> fn(&'a Cli<'a>) -> BoxFuture<'a, AgentModels>,
    pub(super) plan: Option<Plan>,
}

/// An agent that has nothing but a model.
const PLAIN: Known = Known {
    home: None,
    account_files: &[],
    identity: |_, _| None,
    install: "",
    install_folder: None,
    brew: None,
    winget: None,
    package: None,
    update: Some("update"),
    newest: |_, _| Box::pin(ready(None)),
    version_in,
    is_newer: is_higher,
    prompt_flag: None,
    model_flag: "--model",
    effort_flag: None,
    context_flag: None,
    name_flag: None,
    permissions: Mode::NONE,
    usual_permissions: Permissions::Unrestricted,
    output: Mode {
        starts: &[(Output::Standard, &[])],
        ..Mode::NONE
    },
    fast: Mode::NONE,
    always: &[],
    model_line: None,
    resume: None,
    lists_conversations: false,
    starts_at: [&[], &[]],
    shown: |_, _, _| None,
    background: None,
    keeps: |_, _| true,
    keeps_permissions: |_| false,
    chat: Chat::None,
    chat_note: |_| None,
    questions: &[],
    changes_any_time: false,
    model_named: |_| None,
    model_called: |_| None,
    note_variable: CONTEXT_VARIABLE,
    note_words: |_| Vec::new(),
    noted: |_, _| None,
    lacks_note: |_, _, _| false,
    prepare: |_, _, _| Ok(()),
    models: |_| Box::pin(ready(AgentModels::default())),
    plan: None,
};

/// What npm, pnpm and bun install.
pub(super) struct Package {
    /// Its name and the tag of the channel that the person follows.
    pub name: fn(&Current) -> (&'static str, &'static str),
    /// It works only after its install script ran.
    pub needs_script: bool,
}

/// How a program of the agent says how much of the plan is used.
pub(super) struct Plan {
    pub arguments: &'static [&'static str],
    /// It answers requests. Another one says it by itself.
    pub is_asked: bool,
    pub read: for<'a> fn(&'a mut Process) -> BoxFuture<'a, Result<Vec<UsageLimit>, String>>,
}

/// How an agent shows a conversation that goes on without a terminal.
pub(super) struct Background {
    /// The word before the short name of its session.
    pub word: &'static str,
    /// The session that goes on with a conversation, by the folder of the account and the folder that
    /// the agent works in.
    pub session: fn(&Path, Option<&Path>, &str) -> Option<String>,
}

#[derive(PartialEq, Eq)]
pub(super) enum Chat {
    None,
    /// The agent in the terminal reports to the chat.
    Linked,
    /// The chat runs the agent's server in place of its terminal.
    Served,
}

/// How a running agent takes another model.
pub(super) enum ModelLine {
    /// The effort has a line of its own.
    Apart,
    /// One line has it all, with this before the effort and the context window.
    Together(&'static str, &'static str),
}

/// Something that a person chooses for an agent: when it asks, how much it shows, how fast it is.
pub(super) struct Mode<T: 'static> {
    /// Each choice that it has, with the words that start it so.
    pub starts: &'static [(T, &'static [&'static str])],
    /// The lines that change it while it runs.
    pub lines: &'static [(T, &'static str)],
    /// The flags that tell the choice of a running one. The first that names a known one counts.
    pub flags: &'static [Flag<T>],
    /// What it does without any of them.
    pub usual: Option<T>,
}

pub(super) enum Flag<T: 'static> {
    /// It stands alone. Without a choice, nobody knows what the agent does.
    Alone(&'static str, Option<T>),
    /// The word after it starts so, and names one of these.
    Word(&'static str, &'static str, &'static [(&'static str, T)]),
    /// The word after it is JSON that starts so, and its member names one of these.
    Member(
        &'static str,
        &'static str,
        &'static str,
        &'static [(&'static str, T)],
    ),
}

impl<T: Copy + PartialEq> Mode<T> {
    const NONE: Self = Self {
        starts: &[],
        lines: &[],
        flags: &[],
        usual: None,
    };

    pub(super) fn start(&self, choice: T) -> Option<&'static [&'static str]> {
        let start = self.starts.iter().find(|(own, _)| *own == choice);
        start.map(|(_, words)| *words)
    }

    pub(super) fn line(&self, choice: T) -> Option<&'static str> {
        let line = self.lines.iter().find(|(own, _)| *own == choice);
        line.map(|(_, line)| *line)
    }

    pub(super) fn choices(&self) -> Vec<T> {
        self.starts.iter().map(|(choice, _)| *choice).collect()
    }

    pub(super) fn read(&self, arguments: &[String]) -> Option<T> {
        for flag in self.flags {
            let (word, choices) = match flag {
                Flag::Alone(flag, choice) if stands_in(arguments, flag) => return *choice,
                Flag::Alone(..) => continue,
                Flag::Word(flag, start, choices) => (
                    last_value(arguments, flag, start)
                        .and_then(|word| word.strip_prefix(start))
                        .map(|word| word.trim_matches('"').to_owned()),
                    choices,
                ),
                Flag::Member(flag, start, member, choices) => (
                    last_value(arguments, flag, start)
                        .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
                        .and_then(|json| json[*member].as_str().map(str::to_owned)),
                    choices,
                ),
            };
            let named = choices
                .iter()
                .find(|(name, _)| Some(*name) == word.as_deref());
            if let Some((_, choice)) = named {
                return Some(*choice);
            }
        }
        self.usual
    }

    /// What says the choice in these words, as it stands there.
    pub(super) fn said(&self, arguments: &[String]) -> Vec<String> {
        self.flags
            .iter()
            .filter_map(|flag| match flag {
                Flag::Alone(flag, _) => stands_in(arguments, flag).then(|| (*flag).to_owned()),
                Flag::Word(flag, start, _) | Flag::Member(flag, start, ..) => {
                    let value = last_value(arguments, flag, start).and_then(shell_word)?;
                    Some(format!("{flag} {value}"))
                }
            })
            .collect()
    }
}

fn stands_in(arguments: &[String], flag: &str) -> bool {
    arguments.iter().skip(1).any(|argument| argument == flag)
}

/// What a person picked, as far as the agent has it, and else what it does usually.
impl Known {
    pub(super) fn permissions_of(&self, pick: &AgentPick) -> Permissions {
        let picked = pick.permissions;
        let has = picked.filter(|mode| self.permissions.start(*mode).is_some());
        has.unwrap_or(self.usual_permissions)
    }

    pub(super) fn output_of(&self, pick: &AgentPick) -> Output {
        let picked = pick.output;
        let has = picked.filter(|output| self.output.start(*output).is_some());
        has.unwrap_or_else(|| self.usual_output())
    }

    /// What a person can choose of how much it shows.
    pub(super) fn outputs(&self) -> Vec<Output> {
        let outputs = self.output.choices();
        if outputs.len() > 1 {
            outputs
        } else {
            Vec::new()
        }
    }

    pub(super) fn usual_output(&self) -> Output {
        let quiet = self.output.start(Output::Quiet);
        quiet.map_or(Output::Standard, |_| Output::Quiet)
    }

    pub(super) fn fast_of(&self, pick: &AgentPick) -> bool {
        pick.fast && self.fast.start(true).is_some()
    }
}

impl Agent {
    pub(crate) fn known(self) -> &'static Known {
        match self {
            Self::Claude => &claude::KNOWN,
            Self::Codex => &codex::KNOWN,
            Self::Copilot => &copilot::KNOWN,
            Self::Cursor => &cursor::KNOWN,
            Self::Opencode => &opencode::KNOWN,
            Self::Antigravity => &antigravity::KNOWN,
        }
    }

    pub(crate) fn not_installed(self) -> Text {
        text!(
            "{agent} is not installed on this computer.",
            agent = self.label()
        )
    }

    pub(crate) fn runs_in_chat(self) -> bool {
        self.known().chat == Chat::Served
    }

    pub(crate) fn has_chat(self) -> bool {
        self.known().chat != Chat::None
    }

    pub(crate) fn model_name(self, id: &str) -> Option<String> {
        (self.known().model_called)(id)
    }

    /// The variable of its process that tells its account, or whether Kodosi started it.
    pub(crate) fn shown_variable(self) -> &'static str {
        let known = self.known();
        known
            .home
            .map_or(known.note_variable, |(_, variable)| variable)
    }

    pub(super) fn conversation_name(self, name: &str) -> Option<&str> {
        let (_, refused) = self.known().name_flag?;
        let name = name.trim();
        (!name.is_empty()
            && name.chars().count() <= 100
            && !name.contains(|letter: char| letter.is_control() || refused.contains(&letter)))
        .then_some(name)
    }

    pub(crate) fn rename_line(self, name: &str) -> Option<String> {
        self.conversation_name(name)
            .map(|name| format!("/rename {name}"))
    }

    /// What the chat of a running agent says about its model, with Kodosi's name for it.
    pub(crate) fn running(self, runs: AgentSettings) -> Option<AgentSettings> {
        let model = (self.known().model_named)(runs.model.as_deref()?)?.to_owned();
        Some(AgentSettings {
            model: Some(model),
            ..runs
        })
        .filter(AgentSettings::is_valid)
    }

    pub(crate) fn account_folder(
        self,
        home: &Path,
        variable: Option<String>,
    ) -> Option<std::path::PathBuf> {
        let (usual, _) = self.known().home?;
        Some(
            variable
                .map(std::path::PathBuf::from)
                .filter(|folder| folder.is_absolute())
                .map_or_else(|| home.join(usual), |folder| folder.components().collect()),
        )
    }

    /// Its command with the note of Kodosi.
    pub(super) fn with_context(self, command: &str, notes: &Notes) -> String {
        let known = self.known();
        (known.noted)(command, notes).unwrap_or_else(|| {
            let words = (known.note_words)(notes);
            let words = words.iter().map(|word| as_shell_word(&notes.shell, word));
            [vec![command.to_owned()], words.collect()]
                .concat()
                .join(" ")
        })
    }

    pub(crate) fn started_without_note(
        self,
        arguments: &[String],
        variable: Option<&str>,
        notes: &Notes,
    ) -> bool {
        !arguments.is_empty() && (self.known().lacks_note)(arguments, variable, notes)
    }
}
