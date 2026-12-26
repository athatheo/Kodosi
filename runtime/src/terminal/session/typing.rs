//! What is typed into a terminal, in which order and for whom.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use kodosi_pty::KodosiPty;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use super::screen::Screen;
use crate::{
    Error, Result,
    agents::Agent,
    terminal::{TYPING, mailbox::reserve, someone_typing},
};

/// Hears once what became of input: all of it was written, or why not. Once its writer left, it is
/// enough that it began.
pub(super) type Done = Box<dyn FnOnce(Result<()>) + Send>;

/// A message that lies in the composer of an agent. Only its sender gives it its Enter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Line {
    delivery: Uuid,
    connection: Option<Uuid>,
    group: u32,
    agent: Agent,
}

impl Line {
    /// A message of this delivery, from this view if a view sent it, for the agent that runs in
    /// this process group.
    pub(super) const fn new(
        delivery: Uuid,
        connection: Option<Uuid>,
        group: u32,
        agent: Agent,
    ) -> Self {
        Self {
            delivery,
            connection,
            group,
            agent,
        }
    }
}

/// Input that waits for its turn, and who hears what became of it.
pub(super) struct PendingWrite {
    bytes: Bytes,
    offset: usize,
    recipient: Option<Line>,
    authorization: Option<CancellationToken>,
    done: Option<Done>,
    budget: OwnedSemaphorePermit,
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        self.finish(Err(Error::Other(
            "Input delivery was interrupted; do not retry automatically.".to_owned(),
        )));
    }
}

impl PendingWrite {
    pub(super) fn new(
        bytes: Bytes,
        budget: &Arc<Semaphore>,
        authorization: Option<CancellationToken>,
    ) -> Result<Self> {
        Ok(Self {
            budget: reserve(budget, bytes.len(), 0)?,
            bytes,
            offset: 0,
            recipient: None,
            authorization,
            done: None,
        })
    }

    /// Whether its writer left before it began. What began goes in whole.
    pub(super) fn is_cancelled(&self) -> bool {
        self.offset == 0 && self.writer_left()
    }

    fn writer_left(&self) -> bool {
        self.authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    }

    /// Who hears what became of it.
    pub(super) fn tells(&mut self, done: Done) {
        self.done = Some(done);
    }

    /// It counts only for as long as the view that it came from is connected.
    pub(super) fn lasts_with(&mut self, view: CancellationToken) {
        self.authorization = Some(view);
    }

    /// It does not go in, and its writer hears why.
    pub(super) fn refuse(mut self, error: Error) {
        self.finish(Err(error));
    }

    fn finish(&mut self, result: Result<()>) {
        if let Some(done) = self.done.take() {
            done(result);
        }
    }

    /// Makes a paste of the text, so that its line breaks do not count as Enter.
    async fn encode(&mut self, budget: &Arc<Semaphore>, screen: &Screen) -> Result<()> {
        let text = std::str::from_utf8(&self.bytes)
            .map_err(|_| Error::Invalid("A message must be text.".to_owned()))?
            .to_owned();
        let bytes = screen.ask(move |terminal| terminal.paste(&text)).await?;
        if bytes.len() > self.bytes.len() {
            let held = self.bytes.len();
            self.budget.merge(reserve(budget, bytes.len(), held)?);
        }
        self.bytes = bytes.into();
        Ok(())
    }
}

/// The first line of a new shell, and what was typed before the shell was ready for it.
struct StartLine {
    /// Nothing while what it starts is still being prepared. The shell belongs to the person until
    /// then.
    line: Option<String>,
    /// Something was typed until then, so the line goes over what stands there.
    over: bool,
    since: Instant,
    early: VecDeque<PendingWrite>,
}

pub(super) struct Typing {
    id: Uuid,
    shell: String,
    clear_line: &'static str,
    budget: Arc<Semaphore>,
    start: Option<StartLine>,
    queue: VecDeque<PendingWrite>,
    /// When a person typed last.
    typed_at: Option<Instant>,
    /// The message that waits for its Enter, and how long nobody else gets the terminal for it.
    line: Option<(Line, Instant)>,
    /// Holds the leave to tell a restored agent to go on.
    resume: Option<DropGuard>,
}

impl Typing {
    pub(super) fn new(id: Uuid, shell: &Path, budget: Arc<Semaphore>) -> Self {
        Self {
            id,
            shell: crate::agents::shell_name(shell),
            clear_line: clear_line_keys(shell),
            budget,
            start: None,
            queue: VecDeque::new(),
            typed_at: None,
            line: None,
            resume: None,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.start.is_none() && self.queue.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.start = None;
        self.queue.clear();
    }

    /// Takes the first line, or without one the news that it comes.
    pub(super) fn starts_with(&mut self, line: Option<String>) {
        let over = self.start.take().is_some_and(|start| start.over);
        self.start = Some(StartLine {
            line,
            over,
            since: Instant::now(),
            early: VecDeque::new(),
        });
    }

    /// How long the first line has waited for the shell, if one waits.
    pub(super) fn start_waits(&self) -> Option<Duration> {
        let start = self.start.as_ref()?;
        start.line.is_some().then(|| start.since.elapsed())
    }

    /// The wait for the shell is over. At its prompt the first line is typed, else it is let go,
    /// and what was typed early follows.
    pub(super) fn type_start_line(&mut self, at_prompt: bool) {
        let start = self.start.take_if(|start| start.line.is_some());
        let Some(StartLine {
            line: Some(line),
            over,
            early,
            ..
        }) = start
        else {
            return;
        };
        let clear = if over { self.clear_line } else { "" };
        let line = format!("{clear}{line}\r");
        if !at_prompt {
            tracing::info!(id = %self.id, "the start line was dropped because the shell runs another program");
        } else if let Err(error) = self.add(Bytes::from(line), None) {
            tracing::warn!(id = %self.id, %error, "the start line was not typed");
        }
        self.queue.extend(early);
    }

    /// Types a line at the prompt of the shell, over what stands there.
    pub(super) fn run_line(&mut self, line: &str) -> Result<()> {
        let line = format!("{}{line}\r", self.clear_line);
        self.add(Bytes::from(line), None)?;
        self.change_hands();
        Ok(())
    }

    /// What a paste of these files and this text types, with the files as the shell names them. A
    /// space follows them, so that what a person types next does not stick to a name.
    pub(super) fn pasted(&self, paths: &[PathBuf], text: &str) -> String {
        let paths = paths.iter().map(PathBuf::as_path);
        let mut paste = super::paste::paste_text(&self.shell, paths);
        if !paste.is_empty() {
            paste.push(' ');
        }
        paste.push_str(text);
        paste
    }

    /// Input that takes its room among what waits. Without room it does not come about.
    pub(super) fn write(
        &self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
    ) -> Result<PendingWrite> {
        PendingWrite::new(bytes, &self.budget, authorization)
    }

    /// A restored agent may go on by itself, unless a person was faster.
    pub(super) fn may_resume(&mut self, leave: DropGuard) {
        if self.typed_at.is_none() {
            self.resume = Some(leave);
        }
    }

    /// Something else happens in the terminal now, so the message before it gets no Enter and a
    /// restored agent is not told to go on.
    pub(super) fn change_hands(&mut self) {
        self.line = None;
        self.resume = None;
    }

    /// The program cleared its screen, and the message in its composer with it.
    pub(super) fn forget_message(&mut self) {
        self.line = None;
    }

    pub(super) fn forget_sender(&mut self, connection: Uuid) {
        self.line
            .take_if(|(line, _)| line.connection == Some(connection));
    }

    /// Input from somebody who waits for what becomes of it. Without room for it, they hear so now.
    pub(super) fn awaited(
        &self,
        bytes: Bytes,
        authorization: CancellationToken,
        done: Done,
    ) -> Option<PendingWrite> {
        match self.write(bytes, Some(authorization)) {
            Ok(mut write) => {
                write.tells(done);
                Some(write)
            }
            Err(error) => {
                done(Err(error));
                None
            }
        }
    }

    pub(super) fn add(
        &mut self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
    ) -> Result<()> {
        self.queue.push_back(self.write(bytes, authorization)?);
        Ok(())
    }

    /// What the terminal itself answers its program.
    pub(super) fn reply(&mut self, bytes: Vec<u8>) {
        if let Err(error) = self.add(Bytes::from(bytes), None) {
            tracing::warn!(id = %self.id, %error, "terminal reply dropped because the input queue is full");
        }
    }

    /// Takes the input if it is allowed. Else its writer hears why not.
    pub(super) fn add_if(&mut self, allowed: Result<()>, write: PendingWrite) {
        match allowed {
            Ok(()) => self.add_behind_start(write),
            Err(error) => write.refuse(error),
        }
    }

    /// The keys of a person.
    pub(super) fn add_keys(&mut self, write: PendingWrite) {
        self.change_hands();
        self.typed_at = Some(Instant::now());
        self.add_behind_start(write);
    }

    /// Before the shell is ready, its first line waits, and what others type waits behind that.
    fn add_behind_start(&mut self, write: PendingWrite) {
        match &mut self.start {
            Some(start) if start.line.is_some() => return start.early.push_back(write),
            Some(start) => start.over = true,
            None => {}
        }
        self.queue.push_back(write);
    }

    /// Lets go of input whose writer left before it began. For what began the writer hears now that
    /// it goes in: a program can take long to read it, and who comes back types on after it.
    pub(super) fn drop_cancelled(&mut self, in_flight: bool) {
        let mut index = 0;
        self.queue.retain_mut(|write| {
            let keep = (in_flight && index == 0) || !write.is_cancelled();
            index += 1;
            if keep && write.writer_left() {
                write.finish(Ok(()));
            }
            keep
        });
        if let Some(start) = &mut self.start {
            start.early.retain(|write| !write.is_cancelled());
        }
    }

    /// What the program gets next. A message goes only to the agent that it is for.
    pub(super) fn next(&mut self, pty: &KodosiPty, in_flight: bool) -> Option<Bytes> {
        while let Some(write) = self.queue.front_mut() {
            if in_flight {
                return Some(write.bytes.slice(write.offset..));
            }
            if write.is_cancelled()
                || write.recipient.is_some_and(|line| {
                    // Finish any partially written paste in the same foreground group.
                    pty.foreground_process_group() != Some(line.group)
                        || (write.offset == 0
                            && self.line.is_none_or(|(owner, until)| {
                                owner != line || Instant::now() >= until
                            }))
                })
            {
                self.queue.pop_front();
            } else if write.offset == write.bytes.len() {
                write.finish(Ok(()));
                self.queue.pop_front();
            } else {
                return Some(write.bytes.slice(write.offset..));
            }
        }
        None
    }

    pub(super) fn wrote(&mut self, count: usize) {
        if let Some(write) = self.queue.front_mut() {
            write.offset = (write.offset + count).min(write.bytes.len());
            if write.offset == write.bytes.len() {
                if write.recipient.is_some() && write.bytes.as_ref() == b"\r" {
                    self.line = None;
                }
                write.finish(Ok(()));
                self.queue.pop_front();
            }
        }
    }

    /// Presses a key that nobody typed, unless somebody is at the keys or has a message in the
    /// composer.
    pub(super) fn press(&mut self, key: &'static [u8]) -> Result<()> {
        self.nobody_types()?;
        if self.line.is_some_and(|(_, until)| Instant::now() < until) {
            return Err(Error::Busy);
        }
        self.add(Bytes::from_static(key), None)
    }

    /// Nothing comes between the keys of a person.
    pub(super) fn nobody_types(&self) -> Result<()> {
        match self.typed_at {
            Some(at) if at.elapsed() < TYPING => Err(Error::Text(someone_typing())),
            _ => Ok(()),
        }
    }

    /// Binds a message, or the Enter that follows it, to the agent in front.
    pub(super) async fn address(
        &mut self,
        write: &mut PendingWrite,
        line: Line,
        screen: &Screen,
        resumes: bool,
    ) -> Result<()> {
        let now = Instant::now();
        // A lost acknowledgement must not reserve the terminal indefinitely.
        let current = self.line.filter(|(owner, until)| {
            now < *until && owner.group == line.group && owner.agent == line.agent
        });
        if write.bytes.as_ref() == b"\r" {
            if current.is_none_or(|(owner, _)| owner != line) {
                return Err(Error::EnterHeld);
            }
        } else {
            if current.is_some() {
                return Err(Error::Busy);
            }
            if !resumes && !write.bytes.starts_with(b"/") {
                write.encode(&self.budget, screen).await?;
            }
            self.line = Some((line, now + crate::network::CONTROL_TIMEOUT));
        }
        write.recipient = Some(line);
        if !resumes {
            self.resume = None;
        }
        Ok(())
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_writer_that_left_hears_at_once_that_what_began_goes_in() {
        for (written, in_flight) in [(1, false), (0, true)] {
            let budget = Arc::new(Semaphore::new(16));
            let mut typing = Typing::new(Uuid::nil(), Path::new("zsh"), budget);
            let writer = CancellationToken::new();
            let (heard, hears) = std::sync::mpsc::channel();
            for words in ["began", "waits"] {
                let heard = heard.clone();
                let done: Done = Box::new(move |result| {
                    let _heard = heard.send((words, result.is_ok()));
                });
                let write = typing.awaited(words.into(), writer.clone(), done);
                typing.add_keys(write.unwrap());
            }
            typing.wrote(written);
            typing.drop_cancelled(in_flight);
            assert!(hears.try_recv().is_err(), "it is still there");
            writer.cancel();
            typing.drop_cancelled(in_flight);
            let answers: Vec<_> = hears.try_iter().collect();
            assert_eq!(answers, [("began", true), ("waits", false)]);
        }
    }
}
