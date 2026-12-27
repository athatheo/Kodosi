//! What the fields of a command owe each other, and the limits of values that other parts declare.

use std::collections::BTreeSet;

use super::{
    Command, MARK_TEXT_BYTES, PushEnvironment, PushPlatform, REPORT_NOTE_BYTES, StartSize,
};
use crate::{
    Error, Result,
    agents::{AgentChoiceChange, AgentStart},
    canvas::{MOST_PATHS, is_address},
    chat::MOST_RELAYED,
    check::{self, Checked, id, invalid, text, writing},
    dosi::{DosiFile, MAX_INSTRUCTIONS_BYTES, MAX_MESSAGE_BYTES, MAX_OPTION_BYTES, MAX_OPTIONS},
    files::{MOST_MESSAGE_FILES, MOST_PASTED_FILES, MOST_PASTED_PATHS, MOST_PASTED_TEXT},
    identity::friends::parse_invite,
    ids::parse_id,
    shared_screen::ScreenShown,
    speech::{Feed, MAX_LISTEN_TIME, ProjectKey, Source},
};

const MOST_WINDOW_WORDS: usize = 512;
const MOST_SPOKEN_BYTES: usize = 256 * 1024;
const MOST_AUDIO_BYTES: usize = 44_000;
const MOST_LISTEN_WORDS: usize = 400;
const MOST_LISTEN_WORD_BYTES: usize = 400;

impl Command {
    pub fn validate(&self) -> Result<()> {
        let ids = [
            Some(self.request_id()),
            self.session_id(),
            self.incarnation_id(),
            self.project_id(),
        ];
        for id in ids.into_iter().flatten() {
            parse_id(id)?;
        }
        self.check()?;
        self.check_together()
    }

    fn check_together(&self) -> Result<()> {
        match self {
            Self::CreateSession { .. } => self.check_start()?,
            Self::Message { text, .. } if text.trim().is_empty() || text.len() > MOST_RELAYED => {
                return invalid(format!(
                    "A message has 1 to {MOST_RELAYED} bytes. Put longer text in a file and name the file."
                ));
            }
            Self::Paste {
                text,
                pictures,
                files,
                ..
            } => {
                if !text.is_empty() || pictures.is_empty() && files.is_empty() {
                    writing(text, "paste", MOST_PASTED_TEXT)?;
                }
                if pictures.len() > MOST_PASTED_FILES
                    || pictures.len() + files.len() > MOST_PASTED_PATHS
                {
                    return invalid("Invalid file list for a paste.");
                }
            }
            Self::Befriend { username, .. } if parse_invite(username).is_none() => {
                check::user(username, "username")?;
            }
            Self::SubmitReport { target, note, .. }
                if !note.is_empty()
                    || !matches!(
                        target,
                        super::ReportTarget::Person { .. }
                            | super::ReportTarget::ProjectMessage { .. }
                    ) =>
            {
                writing(note, "note", REPORT_NOTE_BYTES)?;
            }
            Self::CanvasMark { pictures, text, .. } => {
                message_files(pictures, &[])?;
                if !text.trim().is_empty() {
                    writing(text, "text", MARK_TEXT_BYTES)?;
                }
            }
            Self::RegisterPush {
                platform,
                token,
                environment,
                ..
            } => push_token(*platform, token, *environment)?,
            Self::CanvasShow {
                paths,
                address,
                browser,
                screen,
                code,
                ..
            } => {
                if let Some(target) = code {
                    if !target.valid()
                        || !paths.is_empty()
                        || address.is_some()
                        || *browser
                        || screen.is_some()
                    {
                        return invalid("Show one code target at a time.");
                    }
                } else {
                    shown(paths, address.as_deref(), *browser, screen.as_ref())?;
                }
            }
            Self::ChatSend {
                pictures, files, ..
            } => message_files(pictures, files)?,
            Self::DosiSend {
                text,
                pictures,
                files,
                ..
            } => {
                message_files(pictures, files)?;
                if !text.is_empty() || pictures.is_empty() && files.is_empty() {
                    writing(text, "message", MAX_MESSAGE_BYTES)?;
                }
            }
            Self::DosiAnswer { choices, .. } => {
                if choices.is_empty() || choices.len() > MAX_OPTIONS + 1 {
                    return Err(Error::Refused(text!(
                        "Choose one to eight answers, and add at most one of your own."
                    )));
                }
                if choices.iter().any(|choice| choice.trim().is_empty()) {
                    return Err(Error::Refused(text!("An answer cannot be empty.")));
                }
            }
            Self::DosiAsk {
                options,
                keys,
                terminal,
                ..
            } => choices(options, keys, terminal.is_some())?,
            Self::DosiWriteFile {
                file,
                text: Some(text),
                ..
            } => match file {
                DosiFile::Memory => crate::dosi::check_memory(text)?,
                DosiFile::Instructions if text.trim().is_empty() => {}
                DosiFile::Instructions => writing(text, "instructions", MAX_INSTRUCTIONS_BYTES)?,
            },
            Self::MeetingHeard { words, until, .. } => {
                let fits = words.len() <= MOST_LISTEN_WORDS
                    && *until <= MAX_LISTEN_TIME
                    && words.iter().all(|word| {
                        word.text.len() <= MOST_LISTEN_WORD_BYTES
                            && word.start <= word.end
                            && word.end <= MAX_LISTEN_TIME
                    });
                if !fits {
                    return invalid(
                        "Give the words of a call in small parts, each with its times.",
                    );
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Command {
    /// A session starts with one thing: a shell, a command, an agent, a conversation, or what
    /// another session has.
    fn check_start(&self) -> Result<()> {
        let Self::CreateSession {
            name,
            working_dir,
            resume,
            branch,
            command,
            agent,
            prompt,
            like,
            ..
        } = self
        else {
            return Ok(());
        };
        if !name.is_empty() {
            check::name(name, "name")?;
        }
        if let Some(branch) = branch {
            crate::worktree::check_branch_text(branch)?;
        }
        let starts = command.is_some() || agent.is_some();
        let refusals = [
            (
                prompt.is_some() && !starts,
                "A prompt needs an agent or a command.",
            ),
            (
                command.is_some() && agent.is_some(),
                "Start either a command or an agent.",
            ),
            (
                starts && resume.is_some(),
                "A resumed conversation starts without a command.",
            ),
            (
                like.is_some() && (starts || resume.is_some() || prompt.is_some()),
                "A session like another starts without a command, an agent, a conversation or a prompt.",
            ),
            (
                branch.is_some() && resume.is_some(),
                "A conversation resumes in its own folder, not on a new branch.",
            ),
            (
                branch.is_some() && working_dir.is_none(),
                "A new branch needs the folder of its repository.",
            ),
            (
                resume.is_some() && working_dir.is_none(),
                "A conversation resumes in its folder. Name it.",
            ),
        ];
        match refusals.into_iter().find(|(refused, _)| *refused) {
            Some((_, why)) => invalid(why),
            None => Ok(()),
        }
    }
}

fn shown(
    paths: &[String],
    address: Option<&str>,
    browser: bool,
    screen: Option<&ScreenShown>,
) -> Result<()> {
    let nothing = paths.is_empty() && address.is_none() && !browser && screen.is_none();
    if nothing || paths.len() > MOST_PATHS {
        return invalid(format!(
            "Show 1 to {MOST_PATHS} files, an address, the browser or the screen."
        ));
    }
    if let Some(ScreenShown::Window { words }) = screen
        && (words.trim().is_empty() || words.len() > MOST_WINDOW_WORDS)
    {
        return invalid(format!(
            "Name the window in 1 to {MOST_WINDOW_WORDS} bytes of its app or title."
        ));
    }
    if address.is_some_and(|address| !is_address(address)) {
        return invalid("Show a web address (http or https) or a file address (file).");
    }
    Ok(())
}

fn message_files(pictures: &[String], files: &[String]) -> Result<()> {
    if pictures.len() + files.len() > MOST_MESSAGE_FILES {
        return Err(Error::Text(crate::files::too_many_files()));
    }
    Ok(())
}

/// The choices of a question. Keys and choices of a session's own question go to that session.
fn choices(options: &[String], keys: &[String], session: bool) -> Result<()> {
    let bare_key = |choice: &String| {
        let mut letters = choice.trim().chars();
        letters.next().is_some_and(|letter| letter.is_ascii()) && letters.next().is_none()
    };
    let typed = |keys: &String| keys.len() <= MAX_OPTION_BYTES && !keys.contains(char::is_control);
    if !(1..=MAX_OPTIONS).contains(&options.len()) {
        return invalid("Give one to eight choices.");
    }
    if options.iter().collect::<BTreeSet<_>>().len() < options.len() {
        return invalid("Each choice must be different.");
    }
    if !keys.is_empty() && !(session && keys.len() == options.len()) {
        return invalid("Give the keys of every choice, and the session they go to.");
    }
    if session && options.iter().any(bare_key) {
        return invalid(
            "Give each choice the words that the person reads, = and what to type, as Allow=y.",
        );
    }
    if !keys.iter().all(typed) {
        return invalid(format!(
            "keys must contain at most {MAX_OPTION_BYTES} bytes without control characters"
        ));
    }
    Ok(())
}

fn push_token(
    platform: PushPlatform,
    token: &str,
    environment: Option<PushEnvironment>,
) -> Result<()> {
    let refusal = match (platform, environment) {
        (PushPlatform::Apns, None) => {
            "An APNs token needs the environment development or production."
        }
        (PushPlatform::Apns, Some(_))
            if !(64..=200).contains(&token.len())
                || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            "An APNs token has 64 to 200 hexadecimal digits."
        }
        (PushPlatform::Fcm, Some(_)) => "An FCM token has no environment.",
        (PushPlatform::Fcm, None)
            if !(1..=4096).contains(&token.len())
                || !token.bytes().all(|byte| matches!(byte, b' '..=b'~')) =>
        {
            "An FCM token has 1 to 4096 printable ASCII characters."
        }
        _ => return Ok(()),
    };
    invalid(refusal)
}

impl Checked for AgentStart {
    fn check(&self) -> Result<()> {
        check::choice(&self.account, "account")?;
        let given = [&self.model, &self.effort, &self.context];
        let mut given = given
            .into_iter()
            .flatten()
            .filter(|value| !value.is_empty());
        given.try_for_each(|value| check::choice(value, "choice"))
    }
}

impl Checked for AgentChoiceChange {
    fn check(&self) -> Result<()> {
        let Self::Pick(pick) = self else {
            return Ok(());
        };
        let given = [&pick.account, &pick.model, &pick.effort, &pick.context];
        given
            .into_iter()
            .try_for_each(|value| check::choice(value, "choice"))
    }
}

impl Checked for crate::provider::ConversationIdentity {
    fn check(&self) -> Result<()> {
        id(&self.native_conversation_id, "conversation")
    }
}

impl Checked for crate::dosi::DosiContext {
    fn check(&self) -> Result<()> {
        id(&self.terminal, "terminal")?;
        id(&self.project, "project")
    }
}

impl Checked for crate::projects::Action {
    fn check(&self) -> Result<()> {
        self.validate()
    }
}

impl Checked for ProjectKey {
    fn check(&self) -> Result<()> {
        text(&self.0, "key", 1024)
    }
}

impl Checked for Source {
    fn check(&self) -> Result<()> {
        match self {
            Self::Dictation { .. } => Ok(()),
            Self::Meeting { call, .. } => id(call, "call"),
            Self::Read {
                text: words,
                language,
            } => {
                let empty = words.trim().is_empty();
                if empty || words.len() > MOST_SPOKEN_BYTES || words.contains('\0') {
                    return invalid("Invalid speech text.");
                }
                text(language, "language", 64)
            }
        }
    }
}

impl Checked for Feed {
    fn check(&self) -> Result<()> {
        match self {
            Self::Audio { data } => text(data, "audio", MOST_AUDIO_BYTES),
            _ => Ok(()),
        }
    }
}

impl Checked for StartSize {
    fn check(&self) -> Result<()> {
        self.geometry().map(drop)
    }
}

impl StartSize {
    pub(crate) fn geometry(
        self,
    ) -> Result<(crate::terminal::TerminalSize, crate::terminal::CellPixels)> {
        let size = crate::terminal::TerminalSize::new(self.rows, self.cols)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        let cell = crate::terminal::CellPixels {
            width: self.cell_width_pixels,
            height: self.cell_height_pixels,
        };
        Ok((size, cell))
    }
}
