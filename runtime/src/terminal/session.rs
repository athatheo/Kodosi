//! A session on this computer, as the rest of the runtime reaches it. It hands the session's task a step.

use std::{
    future::{Future, ready},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use futures_util::future::BoxFuture;
use kodosi_pty::Foreground;
use tokio::sync::{Semaphore, broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::emulator::SessionTerminal;
use super::mailbox::{Answer, Mailbox, refused};
use super::{Subscription, Terminal, TerminalMetadata, ViewSize};
use crate::{
    Error, Result,
    agents::Agent,
    canvas::CanvasHandle,
    chat::ChatHandle,
    files::{self, SentFile},
    network::{HostRequest, PublishedFrame},
};

mod host_requests;
mod input;
mod launch;
mod paste;
mod program;
mod record;
mod report;
mod screen;
mod size;
mod task;
mod typing;

pub(crate) use launch::NewSession;

use size::Controller;
use task::{Completion, Step, Task};
pub(crate) use typing::Enter;
use typing::{Done, PendingWrite};

const STOP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub(crate) struct TerminalSession {
    pub incarnation_id: Uuid,
    pub(crate) process: Option<kodosi_os::process::Identity>,
    pub canvas: CanvasHandle,
    pub chat: ChatHandle,
    pub record: watch::Sender<TerminalMetadata>,
    pub prompt: watch::Receiver<bool>,
    mailbox: Mailbox<Step>,
    pub host_requests: mpsc::Sender<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    completion: watch::Receiver<Completion>,
    input_budget: Arc<Semaphore>,
    files: PathBuf,
}

impl TerminalSession {
    pub(crate) fn output(&self) -> broadcast::Receiver<PublishedFrame> {
        self.output.subscribe()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.mailbox.is_closed()
    }

    /// A command can follow `cd` before the shell reports the new folder.
    /// Only the terminal can update the session's working directory.
    pub(crate) fn refresh_directory(&self) -> Answer<()> {
        self.ask(|task| {
            task.observe_directory();
            Box::pin(ready(Ok(())))
        })
    }

    fn step(
        &self,
        work: impl for<'a> FnOnce(&'a mut Task) -> BoxFuture<'a, ()> + Send + 'static,
    ) -> Result<()> {
        self.mailbox.send(Box::new(work))
    }

    /// Does the work in the session's task, unless nobody waits for its answer any more.
    fn ask<T: Send + 'static>(
        &self,
        work: impl for<'a> FnOnce(&'a mut Task) -> BoxFuture<'a, Result<T>> + Send + 'static,
    ) -> Answer<T> {
        self.mailbox.ask(|reply| {
            Box::new(|task| {
                Box::pin(async move {
                    if !reply.is_closed() {
                        drop(reply.send(work(task).await));
                    }
                })
            })
        })
    }

    /// Hands input over. The answer comes when all of it is written.
    fn write(
        &self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
        take: impl for<'a> FnOnce(&'a mut Task, PendingWrite) -> BoxFuture<'a, ()> + Send + 'static,
    ) -> Answer<()> {
        PendingWrite::new(bytes, &self.input_budget, authorization)
            .and_then(|mut write| {
                self.mailbox.post(|reply| {
                    write.tells(Box::new(|result| drop(reply.send(result))));
                    Box::new(|task| take(task, write))
                })
            })
            .unwrap_or_else(refused)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn input(&self, connection: Uuid, bytes: Bytes) -> Result<()> {
        let write = PendingWrite::new(bytes, &self.input_budget, None)?;
        self.step(move |task| Box::pin(task.take_typing(connection, write)))
    }

    async fn paste_here(
        &self,
        pictures: Vec<SentFile>,
        mut paths: Vec<PathBuf>,
        text: String,
    ) -> Result<()> {
        if !pictures.is_empty() {
            let folder = self.files.clone();
            let mut kept = tokio::task::spawn_blocking(move || {
                pictures
                    .iter()
                    .map(|file| files::keep_file(&folder, file))
                    .collect::<Result<Vec<_>>>()
            })
            .await
            .unwrap_or_else(|error| {
                Err(Error::Other(format!("The pictures were not kept: {error}")))
            })
            .map_err(Error::before_send)?;
            kept.append(&mut paths);
            paths = kept;
        }
        self.mailbox
            .post(|reply| {
                let done: Done = Box::new(|result| drop(reply.send(result)));
                Box::new(|task| Box::pin(task.paste(None, paths, text, done)))
            })
            .map_err(Error::before_send)?
            .await
    }

    /// A message for this agent and no other.
    pub(crate) fn prompt(&self, bytes: Bytes, agent: Agent, delivery: Uuid) -> Answer<()> {
        self.send_message(bytes, delivery, Some(agent))
    }

    fn send_message(&self, bytes: Bytes, delivery: Uuid, expected: Option<Agent>) -> Answer<()> {
        self.write(bytes, None, move |task, write| {
            Box::pin(task.take_message(write, delivery, None, expected))
        })
    }

    pub(crate) fn await_resume(&self) -> Result<CancellationToken> {
        let token = CancellationToken::new();
        self.chat.await_resume(token.clone().drop_guard())?;
        let guard = token.clone().drop_guard();
        self.step(|task| {
            task.typing.may_resume(guard);
            done()
        })?;
        Ok(token)
    }

    pub(crate) fn resume_input(
        &self,
        bytes: Bytes,
        token: CancellationToken,
        delivery: Uuid,
    ) -> Answer<()> {
        self.write(bytes, Some(token), move |task, write| {
            Box::pin(task.take_resume(write, delivery))
        })
    }

    pub(crate) fn primary_history(&self) -> Answer<Vec<u8>> {
        self.ask(|task| Box::pin(task.screen.ask(SessionTerminal::primary_history)))
    }

    /// Types this line at the prompt.
    pub(crate) fn run(&self, line: String) -> Answer<()> {
        self.ask(move |task| Box::pin(ready(task.run_line(&line))))
    }

    /// Types this line as soon as the new shell waits at its prompt.
    pub(crate) fn start(&self, line: String, enter: Enter) -> Result<()> {
        self.step(move |task| {
            task.typing.starts_with(line, enter);
            done()
        })
    }

    /// What the first line starts is prepared, so it can run.
    pub(crate) fn start_is_prepared(&self) -> Result<()> {
        self.step(|task| {
            task.typing.start_is_prepared();
            done()
        })
    }

    pub(crate) fn offer_continue(&self) -> Result<()> {
        self.step(|task| {
            task.offer_continue();
            done()
        })
    }

    pub(crate) fn foreground(&self, variable: &'static str) -> Answer<Foreground> {
        self.ask(|task| Box::pin(ready(Ok(task.pty.foreground(variable)))))
    }

    pub(crate) fn close(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        self.mailbox.close();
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
}

impl Terminal for TerminalSession {
    fn subscribe(&self) -> Answer<Subscription> {
        self.ask(|task| {
            Box::pin(async move {
                let view = task.screen.subscribe().await?;
                task.tell_presence();
                Ok(view)
            })
        })
    }

    fn focus(&self, connection: Uuid, focused: bool, returning: bool) -> Answer<()> {
        self.ask(move |task| {
            Box::pin(async move {
                let lifetime = task.screen.views().authorization(connection)?;
                task.focus_view(Controller::Local(connection), lifetime, focused, !returning)
                    .await
            })
        })
    }

    fn resize(&self, connection: Uuid, size: ViewSize, claim: bool) -> Answer<()> {
        self.ask(move |task| {
            Box::pin(async move {
                let lifetime = task.screen.views().authorization(connection)?;
                task.apply_resize(Controller::Local(connection), lifetime, size, claim)
                    .await
            })
        })
    }

    fn read(&self, history: bool) -> Answer<String> {
        self.ask(move |task| Box::pin(task.screen.ask(move |terminal| terminal.text(history))))
    }

    fn write_input(&self, connection: Uuid, bytes: Bytes, _confirm: bool) -> Answer<()> {
        self.write(bytes, None, move |task, write| {
            Box::pin(task.take_typing(connection, write))
        })
    }

    fn send_input(&self, bytes: Bytes) -> Answer<()> {
        self.write(bytes, None, |task, write| {
            task.take_keys(write);
            done()
        })
    }

    fn message(&self, text: String, delivery: Uuid) -> Answer<()> {
        self.send_message(text.into(), delivery, None)
    }

    fn paste(&self, text: String, pictures: Vec<SentFile>, files: Vec<PathBuf>) -> Answer<()> {
        let terminal = self.clone();
        Box::pin(async move {
            let there = paste::all_there(files.clone()).await;
            there.map_err(Error::before_send)?;
            terminal.paste_here(pictures, files, text).await
        })
    }

    fn end(&self, closing: bool) -> Answer<()> {
        if closing {
            Box::pin(self.close())
        } else {
            self.ask(|task| Box::pin(ready(task.interrupt())))
        }
    }
}

fn done() -> BoxFuture<'static, ()> {
    Box::pin(ready(()))
}

#[cfg(all(test, unix))]
mod tests;

#[cfg(all(test, windows))]
mod windows_tests;
