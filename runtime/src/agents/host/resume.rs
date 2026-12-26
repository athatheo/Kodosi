//! The line with which an agent comes back to its conversation.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    Launch, Launcher, Notes, account_command, as_shell_word, shell::facts, start::server_mode,
};
use crate::{
    Error,
    agents::{Agent, live::AgentSettings},
};

/// An agent in front of a terminal: what the system shows of it, and what its chat says.
#[derive(Default)]
pub(crate) struct Front {
    pub(crate) arguments: Vec<String>,
    /// The variable that tells its account.
    pub(crate) variable: Option<String>,
    pub(crate) group: Option<u32>,
    pub(crate) folder: Option<PathBuf>,
    /// The conversation that its chat shows.
    pub(crate) conversation: Option<String>,
    /// Nobody has said anything there.
    pub(crate) silent: bool,
    /// The conversation that the app itself told, without a chat.
    pub(crate) app_conversation: Option<String>,
    /// What changed since its start.
    pub(crate) changed: AgentSettings,
}

/// A line that starts an agent again.
#[derive(Debug, Clone)]
pub(crate) struct AgentLine {
    pub(crate) line: String,
    /// The conversation of the agent that it brings back. Without one the person chooses.
    pub(crate) conversation: Option<String>,
}

impl Launcher {
    /// The line with which the agent in front comes back to its conversation.
    pub(crate) async fn line_back(
        self: &Arc<Self>,
        agent: Agent,
        front: Front,
    ) -> Option<AgentLine> {
        let launcher = Arc::clone(self);
        let finding = move || launcher.find_line_back(agent, &front);
        tokio::task::spawn_blocking(finding).await.ok()?
    }

    fn find_line_back(&self, agent: Agent, front: &Front) -> Option<AgentLine> {
        let (known, notes) = (agent.known(), self.notes());
        let Some((_, variable)) = known.home else {
            return agent.same_line(front, &notes.shell);
        };
        // Windows shows no variables of a program, but it has those of this host.
        let inherited = || {
            cfg!(windows)
                .then(|| std::env::var(variable).ok())
                .flatten()
        };
        let account = front.variable.clone().or_else(inherited);
        let account = agent.account_folder(&self.home, account)?;
        let command = account_command(agent, &self.home, &account);
        let background = known.background.as_ref();
        let attached = |word: &str, session: &str| {
            let short = session.split('-').next().unwrap_or(session);
            let short = as_shell_word(&notes.shell, short);
            AgentLine {
                line: format!("{command} {word} {short}"),
                conversation: Some(session.to_owned()),
            }
        };
        if let (Some(own), [_, word, session]) = (background, front.arguments.as_slice())
            && word == own.word
        {
            return Some(attached(word, session));
        }

        let folder = front.folder.as_deref();
        self.prepare_here(agent, Some(&account), folder);
        let shown = || (known.shown)(&account, front, &notes);
        let conversation = front.conversation.clone().or_else(shown);
        if let (Some(own), Some(conversation)) = (background, &conversation)
            && let Some(session) = (own.session)(&account, folder, conversation)
        {
            return Some(attached(own.word, &session));
        }
        // It has nothing to come back to, so it starts once more.
        let unwritten = front.silent
            && conversation
                .as_deref()
                .is_some_and(|id| !(known.keeps)(&account, id));
        let permissions = unwritten || !(known.keeps_permissions)(&notes);
        let words = agent.chosen(&front.arguments, &front.changed, permissions);
        let command = [vec![command], words].concat().join(" ");
        let line = if unwritten {
            agent.with_context(&command, &notes)
        } else {
            agent.line_to(conversation.as_deref(), &command, &notes)?
        };
        Some(AgentLine { line, conversation })
    }

    /// The line with which an agent goes on with a conversation that it saved.
    pub(crate) async fn line_on(&self, agent: Agent, conversation: &str) -> crate::Result<Launch> {
        if !facts(&self.shell, false).await.has(agent.program()) {
            return Err(Error::Refused(agent.not_installed()));
        }
        let line = agent.line_to(Some(conversation), agent.program(), &self.notes());
        let line =
            line.ok_or_else(|| Error::Invalid("This agent continues no conversation.".to_owned()))?;
        Ok(Launch {
            line,
            opens_in: self.chosen().choice.pick(agent).chat.then_some(agent),
            agent: Some((agent, self.shell_account(agent).await)),
        })
    }
}

impl Agent {
    pub(crate) fn comes_back(self) -> bool {
        self.known().resume.is_some()
    }

    /// The line for an agent of which nothing is known yet.
    pub(crate) fn usual_line_back(self, notes: &Notes) -> Option<String> {
        self.line_to(None, self.program(), notes)
    }

    /// This command at a conversation, or where the person chooses one.
    fn line_to(self, conversation: Option<&str>, command: &str, notes: &Notes) -> Option<String> {
        let words = self.words_to(conversation)?;
        let words = words.iter().map(|word| as_shell_word(&notes.shell, word));
        let line = [vec![self.with_context(command, notes)], words.collect()];
        Some(line.concat().join(" "))
    }

    /// The words that bring it to a conversation, or let the person choose one.
    fn words_to(self, conversation: Option<&str>) -> Option<Vec<String>> {
        let known = self.known();
        let word = known.resume?;
        let alone = word.trim_end_matches('=');
        match conversation {
            Some(id) if word != alone => Some(vec![format!("{word}{id}")]),
            Some(id) => Some(vec![word.to_owned(), id.to_owned()]),
            None => known.lists_conversations.then(|| vec![alone.to_owned()]),
        }
    }

    /// The words that it runs with now, at its conversation and with what changed since.
    fn same_line(self, front: &Front, shell: &Path) -> Option<AgentLine> {
        let served = served_words(front).map(|words| (words, &front.conversation));
        let own = || Some((self.own_words(front)?, &front.app_conversation));
        let (words, conversation) = served.or_else(own)?;
        let words = words.iter().map(|word| as_shell_word(shell, word));
        Some(AgentLine {
            line: words.collect::<Vec<_>>().join(" "),
            conversation: conversation.clone(),
        })
    }

    fn own_words(self, front: &Front) -> Option<Vec<String>> {
        let back = self.words_to(Some(front.app_conversation.as_deref()?))?;
        let (program, rest) = front.arguments.split_first()?;
        if Path::new(program).file_name()? != self.program() {
            return None;
        }
        let [valued, bare] = self.known().starts_at;
        let (replaced, chosen) = chosen_since(&front.changed);
        let kept = without(rest, &[valued, &replaced].concat(), bare);
        Some([vec![program.clone()], kept, chosen, back].concat())
    }
}

/// The same when Kodosi's server runs the agent in place of its terminal.
fn served_words(front: &Front) -> Option<Vec<String>> {
    let conversation = front.conversation.clone()?;
    let [program, action, rest @ ..] = front.arguments.as_slice() else {
        return None;
    };
    if Path::new(program).file_name()? != "kodosi" || action != "acp" {
        return None;
    }
    let (options, server) = rest.split_at(rest.iter().position(|word| word == "--")?);
    let (mut replaced, mut chosen) = chosen_since(&front.changed);
    let mode = server_mode(front.changed.permissions);
    if !mode.is_empty() {
        replaced.push("--mode");
        chosen.extend(mode.iter().map(|word| (*word).to_owned()));
    }
    replaced.extend(["--resume", "--prompt"]);
    let start = [program.as_str(), action, "--resume", &conversation].map(str::to_owned);
    let kept = without(options, &replaced, &[]);
    Some([&start[..], &kept, &chosen, server].concat())
}

/// What changed since the start, as words, and the flags that they replace.
fn chosen_since(changed: &AgentSettings) -> (Vec<&'static str>, Vec<String>) {
    let (mut replaced, mut chosen) = (Vec::new(), Vec::new());
    for (flag, value) in [("--model", &changed.model), ("--effort", &changed.effort)] {
        if let Some(value) = value {
            replaced.push(flag);
            chosen.extend([flag.to_owned(), value.clone()]);
        }
    }
    (replaced, chosen)
}

/// These words without some flags, of which the first take a value.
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

/// Whether the agent of this line only shows a conversation, which goes on without it.
pub(crate) fn only_shows(line: &str) -> bool {
    let mut words = line.rsplit(' ');
    let (session, word, program) = (words.next(), words.next(), words.next());
    session.is_some_and(|session| !session.is_empty())
        && Agent::ALL.into_iter().any(|agent| {
            let background = agent.known().background.as_ref();
            background.is_some_and(|own| word == Some(own.word)) && program == Some(agent.program())
        })
}
