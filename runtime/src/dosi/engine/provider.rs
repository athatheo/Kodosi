//! The agent that works for Dosi. It has a process and a conversation of its own, and what it
//! says there becomes what the turn writes.

use std::ffi::OsString;

use tokio::time::Instant;
use tokio_util::task::AbortOnDropHandle;
use uuid::Uuid;

use super::{
    Engine, IDLE_LIFE, MAX_CONVERSATIONS, SETUP_WAIT,
    adapters::{Adapter, Choice, Event, adapter},
    context, folder,
    process::{self, Child, Said, Spawn},
    saved::{ProviderConversation, Saved, TurnTime},
};
use crate::{
    agents::{Agent, Runner, server::CODEX_START},
    dosi::{DosiFile, TOKEN_VARIABLE, receipt},
    steps::Step,
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key {
    pub conversation: String,
    pub agent: Agent,
    pub account: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Key {
    fn record<'a>(&self, saved: &'a mut Saved) -> Option<&'a mut ProviderConversation> {
        saved.conversations.iter_mut().find(|row| self.matches(row))
    }

    pub(super) fn matches(&self, saved: &ProviderConversation) -> bool {
        saved.conversation == self.conversation
            && saved.agent == self.agent
            && saved.account == self.account
    }
}

/// An agent that starts or runs. Dropping it ends it.
pub(super) struct Process {
    pub key: Key,
    /// Its instructions or settings changed, so it ends after the turn.
    pub outdated: bool,
    /// Since when no turn needs it.
    idle_since: Option<Instant>,
    state: State,
}

enum State {
    Starting(AbortOnDropHandle<std::result::Result<Runner, String>>),
    Running {
        child: Child,
        adapter: Box<dyn Adapter>,
        since: Instant,
        /// It continues a conversation of its own, and said nothing yet.
        resuming: bool,
    },
}

impl Process {
    pub(super) fn child(&self) -> Option<&Child> {
        match &self.state {
            State::Starting(_) => None,
            State::Running { child, .. } => Some(child),
        }
    }

    pub(super) async fn next(&mut self) -> Step<Engine> {
        match &mut self.state {
            State::Starting(runner) => {
                let runner = runner.await.unwrap_or_else(|error| Err(error.to_string()));
                Box::new(move |engine| engine.start(runner))
            }
            State::Running { child, .. } => {
                let said = child.hear().await;
                Box::new(move |engine| engine.agent_said(said))
            }
        }
    }

    /// Codex may be upgrading its account on first startup. Give it the same allowance
    /// as a terminal session, separate from the wait for a submitted turn's receipt.
    pub(super) fn over_at(&self) -> Option<Instant> {
        match &self.state {
            State::Running { adapter, since, .. } if adapter.sets_up() => Some(
                *since
                    + if self.key.agent == Agent::Codex {
                        CODEX_START
                    } else {
                        SETUP_WAIT
                    },
            ),
            State::Running { adapter, since, .. } if adapter.awaiting_receipt() => {
                Some(*since + SETUP_WAIT)
            }
            _ => self.idle_since.map(|since| since + IDLE_LIFE),
        }
    }

    /// Asks the agent to stop. Says whether it can.
    pub(super) fn interrupt(&mut self) -> bool {
        match &mut self.state {
            State::Starting(_) => false,
            State::Running { child, adapter, .. } => {
                adapter.interrupt().is_some_and(|line| child.write(line))
            }
        }
    }

    pub(super) fn rest(&mut self) {
        self.idle_since = Some(Instant::now());
    }
}

impl Engine {
    /// The text of the turn for the agent, after what it missed on other computers or, without a
    /// conversation of its own, after all of this one.
    fn message(&mut self, key: &Key, began: Option<TurnTime>) -> String {
        let (Some(turn), Some(conversation)) = (&self.turn, self.chat.conversation()) else {
            return String::new();
        };
        let latest = conversation.latest();
        let saved = key.record(&mut self.saved);
        let known = saved
            .as_ref()
            .filter(|saved| saved.native_conversation_id.is_some())
            .map(|saved| saved.seen);
        let mut items = known.map_or_else(
            || conversation.items().collect::<Vec<_>>(),
            |seen| conversation.foreign_since(seen),
        );
        items.retain(|item| item.turn != turn.writing.turn());
        let missed = context::catch_up(&items, known.is_none(), crate::clock::now_signed_ms());
        let message = missed.map_or_else(
            || turn.text.clone(),
            |missed| format!("{missed}\n\n{}", turn.text),
        );
        if let Some(saved) = saved {
            saved.seen = latest;
            saved.retired = false;
            saved.last_turn = began.or(saved.last_turn);
        } else {
            self.saved.conversations.push(ProviderConversation {
                conversation: key.conversation.clone(),
                agent: key.agent,
                account: key.account.clone(),
                native_conversation_id: None,
                seen: latest,
                last_turn: began,
                retired: false,
            });
            if self.saved.conversations.len() > MAX_CONVERSATIONS {
                self.saved.conversations.remove(0);
            }
        }
        self.save();
        message
    }

    /// Hands the turn to the agent that runs if it is the right one, or else to a new one.
    pub(super) fn tell_agent(&mut self, key: Key, began: Option<TurnTime>) {
        let message = self.message(&key, began);
        if let Some(turn) = &mut self.turn {
            turn.pending = Some(message);
        }
        if let Some(process) = self.process.as_mut().filter(|process| process.key == key) {
            process.idle_since = None;
            self.send_pending();
        } else {
            self.launch(key);
        }
    }

    /// A turn can arrive before, during or after warm-up. Once handed to the pipe it cannot
    /// be retried safely, even if the child dies before acknowledging it.
    fn send_pending(&mut self) {
        let Some(State::Running {
            child,
            adapter,
            since,
            ..
        }) = self.process.as_mut().map(|process| &mut process.state)
        else {
            return;
        };
        let Some(turn) = self.turn.as_mut().filter(|turn| !turn.stopping) else {
            return;
        };
        if !adapter.sets_up()
            && let Some(message) = turn.pending.take()
        {
            *since = Instant::now();
            if !adapter
                .message(&message)
                .is_some_and(|line| child.write(line))
            {
                self.finish(true, None);
            }
        }
    }

    /// Starts an agent instead of the one that runs. Without a turn it waits for the next one.
    pub(super) fn launch(&mut self, key: Key) {
        if let Err(error) = self.prepare_agent_folder() {
            self.finish(true, Some(format!("Dosi's folder is not ready: {error}")));
            return;
        }
        let runner = self.runners.runner(key.agent, key.account.clone());
        self.process = Some(Process {
            key,
            outdated: false,
            idle_since: self.turn.is_none().then(Instant::now),
            state: State::Starting(AbortOnDropHandle::new(tokio::spawn(runner))),
        });
    }

    fn start(&mut self, runner: std::result::Result<Runner, String>) {
        let Some(key) = self.process.as_ref().map(|process| process.key.clone()) else {
            return;
        };
        let started =
            runner.and_then(|runner| self.spawn(&key, runner).map_err(|error| error.to_string()));
        match started {
            Ok(running) => {
                if let Some(process) = &mut self.process {
                    process.state = running;
                }
                self.send_pending();
            }
            Err(error) => self.finish(true, Some(error)),
        }
    }

    fn spawn(&mut self, key: &Key, runner: Runner) -> std::io::Result<State> {
        let mut adapter = adapter(key.agent)
            .ok_or_else(|| std::io::Error::other("Dosi cannot run on that agent."))?;
        let saved = key.record(&mut self.saved);
        let own = saved
            .as_ref()
            .and_then(|saved| saved.native_conversation_id.clone());
        let resuming = own.is_some();
        // Codex assigns the thread ID. The other agents accept one chosen before launch.
        let own = if !resuming
            && key.agent != Agent::Codex
            && let Some(saved) = saved
        {
            let id = Uuid::now_v7().to_string();
            saved.native_conversation_id = Some(id.clone());
            self.save();
            Some(id)
        } else {
            own
        };
        let system_prompt = folder::system_prompt(
            self.text(DosiFile::Instructions),
            self.text(DosiFile::Memory),
            self.skills_text.as_deref().unwrap_or_default(),
        );
        let launch = adapter.launch(&Choice {
            conversation: own.as_deref(),
            resume: resuming,
            model: key.model.as_deref(),
            effort: key.effort.as_deref(),
            system_prompt: &system_prompt,
            directory: &self.folder,
        });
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
            .map(process::with_kodosi);
        let child = process::spawn(Spawn {
            program: &runner.program,
            arguments: &launch.arguments,
            directory: &self.folder,
            path,
            variables,
            framing: launch.framing,
            first: launch.first,
        })?;
        Ok(State::Running {
            child,
            adapter,
            since: Instant::now(),
            resuming,
        })
    }

    fn agent_said(&mut self, said: Said) {
        let Some(State::Running {
            adapter, resuming, ..
        }) = self.process.as_mut().map(|process| &mut process.state)
        else {
            return;
        };
        match said {
            Said::Line(line) => {
                *resuming = false;
                let said = serde_json::from_str(&line);
                for event in said.map_or_default(|said| adapter.parse(&said)) {
                    self.event(event);
                }
            }
            Said::Exited(error) => {
                let lost = error.as_deref().is_some_and(|error| {
                    let lower = error.to_ascii_lowercase();
                    lower.contains("no conversation found") || lower.contains("session not found")
                });
                if *resuming && lost {
                    return self.conversation_lost();
                }
                let problem = adapter.problem().or(error).unwrap_or_else(|| {
                    text!("Dosi lost contact with the agent. Check what ran before sending again.")
                        .to_string()
                });
                self.finish(true, Some(problem));
            }
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Conversation(id) => {
                let key = self.process.as_ref().map(|process| process.key.clone());
                let known = key.and_then(|key| key.record(&mut self.saved));
                if let Some(known) = known
                    .filter(|known| known.native_conversation_id.as_deref() != Some(id.as_str()))
                {
                    known.native_conversation_id = Some(id);
                    self.save();
                }
                self.send_pending();
            }
            Event::ConversationLost => self.conversation_lost(),
            Event::Reply(line) => {
                let child = self.process.as_ref().and_then(Process::child);
                if child.is_some_and(|child| !child.write(line)) {
                    self.finish(true, None);
                }
            }
            Event::TurnEnd { failed, problem } => self.finish(failed, problem),
            event => self.write(event),
        }
    }

    /// What the agent writes. Nothing waits for it between two turns.
    fn write(&mut self, event: Event) {
        let (Some(turn), Some(chat)) = (&mut self.turn, self.chat.conversation_mut()) else {
            return;
        };
        let done = match event {
            Event::Words {
                block,
                text,
                thought,
                done,
            } => {
                let item = turn.words(chat, &block, &text, thought, done);
                // A final answer can be empty after stripping speech cues.
                if done && item.is_none() {
                    self.chat.out.snapshot |= turn.retract(chat, &block);
                }
                item
            }
            Event::Retract { block } => {
                self.chat.out.snapshot |= turn.retract(chat, &block);
                return;
            }
            Event::ToolStart { id, name, input } => {
                turn.ran_tool = true;
                let shown = receipt::of(&name, &input);
                let started = turn.writing.tool_start(chat, id, shown);
                self.chat.out.items.extend(started);
                return;
            }
            Event::ToolEnd { id, failed, output } => {
                turn.writing.tool_end(chat, &id, failed, &output)
            }
            _ => return,
        };
        if let Some(item) = done {
            turn.shown(&item.id);
            self.chat.out.item(&item);
            self.chat.write(item);
        }
    }

    /// The canvas shows these files for the agent of this turn now.
    pub(crate) fn showed(&mut self, turn: &str, files: Vec<(String, String)>) {
        let running = self.turn.as_ref().map(|turn| &turn.writing);
        let running = running.filter(|writing| writing.turn() == turn);
        let (Some(writing), Some(chat)) = (running, self.chat.conversation_mut()) else {
            return;
        };
        let steps = files.into_iter();
        let steps = steps.filter_map(|(key, name)| writing.showed(chat, key, &name));
        for step in steps.collect::<Vec<_>>() {
            self.chat.out.item(&step);
            self.chat.write(step);
        }
    }

    /// The agent lost its own conversation, so it starts another one and hears all of this one.
    fn conversation_lost(&mut self) {
        let Some(Process { key, .. }) = self.process.take() else {
            return;
        };
        if let Some(saved) = key.record(&mut self.saved) {
            saved.native_conversation_id = None;
        }
        self.save();
        match &self.turn {
            Some(turn) if turn.stopping => self.finish(false, None),
            Some(_) => self.tell_agent(key, None),
            None => {}
        }
    }
}
