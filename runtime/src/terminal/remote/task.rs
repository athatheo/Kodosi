//! The task of a session on another computer. It alone holds the connection, and keeps what waits
//! while that is away.

use std::{collections::VecDeque, pin::Pin};

use futures_util::{StreamExt as _, future::BoxFuture, stream::FuturesUnordered};
use serde_json::Value;
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    controls::{Controls, Queued},
    files::{Files, Outgoing},
    screen::Screen,
};
use crate::{
    Error, Result,
    network::{
        FileUse, Moment, RECONNECT_WAIT, RemoteConnection, RemoteControl, RemoteUpdate,
        TerminalControl, TerminalEnd, connection_lost, file_lost, is_too_old,
    },
    pipe::PipeEnds,
    terminal::{SessionChange, Subscription, Told, mailbox::Reply},
    text::Text,
};

const MOST_HELD: usize = 64;

/// What the task of a session on another computer does with its own state.
pub(super) type Step = Box<dyn for<'a> FnOnce(&'a mut Task) -> BoxFuture<'a, Result<()>> + Send>;

/// Work that waits for the connection. It gets the task then, or hears why it does not go.
type Held = Box<dyn FnOnce(Result<&mut Task>) + Send>;

pub(super) fn reconnecting() -> Text {
    text!("The connection to the other computer is not back yet, so Kodosi did not send this.")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Open,
    Lost {
        since: Instant,
        /// Since when the first words wait, which can be before anybody noticed the loss.
        words: Moment,
    },
    /// Nobody looks, so the connection went away until somebody needs it.
    Paused,
}

impl Link {
    const fn is_lost(self) -> bool {
        matches!(self, Self::Lost { .. })
    }

    fn lost_too_long(self) -> bool {
        matches!(self, Self::Lost { since, .. } if since.elapsed() >= RECONNECT_WAIT)
    }

    /// The first words that wait are too old to go in, and none goes in without them.
    fn typing_is_over(self) -> bool {
        matches!(self, Self::Lost { words, .. } if is_too_old(words))
    }
}

enum Turn {
    Next,
    Failed(Text),
    Stop(Text),
    Ended(TerminalEnd),
}

impl From<Result<()>> for Turn {
    fn from(outcome: Result<()>) -> Self {
        outcome.map_or_else(|error| Self::Failed(error.text()), |()| Self::Next)
    }
}

pub(super) struct Task {
    steps: mpsc::Receiver<Step>,
    cancellation: CancellationToken,
    changes: mpsc::Sender<SessionChange>,
    instance_id: Uuid,
    hidden: watch::Receiver<bool>,
    connection: RemoteConnection,
    host: RemoteControl,
    link: Link,
    screen: Screen,
    controls: Controls,
    files: Files,
    held: VecDeque<Held>,
    /// What still runs over the connection beside this task.
    carrying: FuturesUnordered<JoinHandle<()>>,
}

impl Task {
    pub(super) fn new(
        connection: RemoteConnection,
        steps: mpsc::Receiver<Step>,
        cancellation: CancellationToken,
        changes: mpsc::Sender<SessionChange>,
        instance_id: Uuid,
        hidden: watch::Receiver<bool>,
    ) -> Self {
        Self {
            steps,
            cancellation,
            changes,
            instance_id,
            hidden,
            screen: Screen::new(connection.session.incarnation_id),
            host: connection.control_handle(),
            connection,
            link: Link::Open,
            controls: Controls::default(),
            files: Files::default(),
            held: VecDeque::new(),
            carrying: FuturesUnordered::new(),
        }
    }

    async fn tell(&mut self, told: Told) {
        let change = SessionChange::There {
            id: self.connection.session.id,
            instance: self.instance_id,
            told,
        };
        drop(self.changes.send(change).await);
    }

    pub(super) async fn resume(&mut self, connection: RemoteConnection) -> Result<()> {
        if connection.session.incarnation_id == self.connection.session.incarnation_id
            && self.link != Link::Open
        {
            self.host = connection.control_handle();
            self.connection = connection;
            self.link = Link::Open;
            self.tell(Told::Resumed).await;
        }
        Ok(())
    }

    pub(super) async fn subscribe(&mut self, reply: Reply<Subscription>) -> Result<()> {
        if self.connection.session.dosi {
            drop(reply.send(Err(Error::NotFound)));
            return Ok(());
        }
        self.wake().await;
        self.screen.subscribe(reply);
        self.ask_for_screen().await
    }

    pub(super) fn focus(&mut self, view: Uuid, focused: bool, returning: bool) -> Result<()> {
        let lifetime = self.screen.views().authorization(view)?;
        let lost = self.link.is_lost();
        self.controls
            .focus(view, &lifetime, focused, returning, lost);
        Ok(())
    }

    /// Asks the other computer. The answer comes beside everything else that this task does.
    pub(super) fn ask(&mut self, control: TerminalControl, reply: Reply<Value>) {
        let host = self.host.clone();
        self.carrying.push(tokio::spawn(async move {
            let answer = host.send_control(control).await;
            drop(reply.send(answer.map_err(Error::from)));
        }));
    }

    pub(super) fn open(&mut self, pipe: Uuid, key: String, name: String) -> Result<PipeEnds> {
        let (ends, carrying) = self.host.open_pipe(pipe, key, name)?;
        self.carrying.push(carrying);
        Ok(ends)
    }

    pub(super) async fn take_file(&mut self, file: Outgoing) -> Result<()> {
        self.wake().await;
        if self.link.lost_too_long() || self.link.is_lost() && file.to == FileUse::Paste {
            file.refuse(reconnecting());
        } else {
            self.files.queue(file);
        }
        Ok(())
    }

    async fn send_next_file(&mut self) {
        let carries =
            self.link == Link::Open && (self.connection.session.dosi || self.screen.is_there());
        let lost_since = match self.link {
            Link::Lost { since, .. } => Some(since),
            _ => None,
        };
        let Some(file) = self.files.next(carries, lost_since) else {
            return;
        };
        let result = Box::pin(self.host.send_file(file.file.clone(), file.to));
        let told = self.files.send(file, result);
        self.tell(told).await;
    }

    async fn file_progress(&mut self, sent: u64, total: u64) {
        if let Some(progress) = self.files.progress(sent, total) {
            self.tell(progress).await;
        }
    }

    async fn file_sent(
        &mut self,
        file: Outgoing,
        result: std::result::Result<Option<String>, Text>,
    ) {
        let result = result.and_then(|key| key.ok_or_else(crate::error::other_version));
        self.tell(file.ended(&result)).await;
        file.answer(result);
    }

    /// The connection is gone, and with it the file on its way.
    async fn stop_file(&mut self, reason: Text) {
        if let Some(file) = self.files.stop() {
            self.file_sent(file, Err(reason)).await;
        }
    }

    /// Asks for a paused connection again.
    async fn wake(&mut self) {
        if self.link == Link::Paused {
            self.tell(Told::Wanted).await;
        }
    }

    async fn pause(&mut self) {
        self.link = Link::Paused;
        self.disconnected();
        self.tell(Told::Paused).await;
    }

    fn disconnected(&mut self) {
        self.connection.disconnect();
        self.screen.disconnected();
        self.controls.disconnected();
    }

    /// Waits for the connection to come back, unless nobody looks any more.
    async fn interrupt(&mut self, loss: Text) -> Option<Text> {
        self.screen.forget_left();
        if self.is_unseen() {
            return Some(loss);
        }
        let words = self.controls.words_since();
        self.link = Link::Lost {
            since: Instant::now(),
            words: words.unwrap_or_else(Moment::now),
        };
        self.disconnected();
        self.screen.refuse(&loss);
        self.controls.interrupted(&loss);
        self.stop_file(file_lost()).await;
        self.files.refuse(Some(FileUse::Paste), &reconnecting());
        self.tell(Told::Interrupted(loss)).await;
        None
    }

    /// Whether the screen has no viewers. A chat-only app has no terminal view. An unopened
    /// session has no viewers.
    fn is_unseen(&self) -> bool {
        self.screen.views().is_empty() && (*self.hidden.borrow() || self.screen.size().is_none())
    }

    fn is_idle(&self) -> bool {
        self.controls.is_idle()
            && !self.connection.typing.is_unconfirmed()
            && self.files.is_idle()
            && self.screen.is_idle()
            && self.held.is_empty()
            && self.steps.is_empty()
            && self.carrying.is_empty()
    }

    /// Does the work now, or once the connection is back.
    pub(super) async fn hold(&mut self, work: Held) -> Result<()> {
        self.wake().await;
        if self.link.lost_too_long() {
            work(Err(Error::Text(reconnecting())));
        } else if self.link == Link::Open {
            work(Ok(self));
        } else if self.held.len() < MOST_HELD {
            self.held.push_back(work);
        } else {
            work(Err(Error::Busy));
        }
        Ok(())
    }

    fn refuse_held(&mut self, reason: &Text) {
        for work in self.held.drain(..) {
            work(Err(Error::Text(reason.clone())));
        }
    }

    pub(super) async fn take_control(&mut self, queued: Queued) -> Result<()> {
        if !matches!(queued.control, TerminalControl::Resize { .. }) {
            self.wake().await;
        }
        let typing = &self.connection.typing;
        let too_late = if queued.is_input() {
            self.link.typing_is_over()
        } else {
            self.link.lost_too_long()
        };
        if too_late {
            queued.lose(typing, Error::Text(reconnecting()));
        } else {
            let lost = self.link.is_lost();
            self.controls.queue(queued, &self.screen, typing, lost);
        }
        Ok(())
    }

    /// Asks the other computer for a snapshot, if a view needs one.
    async fn ask_for_screen(&mut self) -> Result<()> {
        if self.link == Link::Open && self.screen.needs_snapshot() {
            self.host.request_checkpoint()?;
            self.screen.asked();
        }
        Ok(())
    }

    async fn update(&mut self, update: Option<RemoteUpdate>) -> Turn {
        let closed = matches!(update, Some(RemoteUpdate::Closed(_)));
        if (closed || matches!(update, None | Some(RemoteUpdate::Ended(_))))
            && let Some(answer) = self.controls.last_answer()
            && let Err(error) = self.controls.answered(answer)
            && !closed
        {
            return Turn::Failed(error.text());
        }
        let outcome = match update {
            None => return Turn::Failed(connection_lost()),
            Some(RemoteUpdate::Ended(end)) => return Turn::Ended(end),
            Some(RemoteUpdate::Closed(reason)) => return Turn::Failed(reason),
            Some(RemoteUpdate::Raw { sequence, bytes }) => self.screen.output(sequence, bytes),
            Some(RemoteUpdate::Resize(to)) => self.screen.resized(to),
            Some(RemoteUpdate::Checkpoint {
                checkpoint,
                next_sequence,
            }) => {
                let metadata = checkpoint.metadata.clone();
                let shown = self.screen.snapshot(checkpoint, next_sequence);
                if shown.is_ok()
                    && let Some(metadata) = metadata
                {
                    self.tell(Told::Metadata(*metadata)).await;
                }
                shown
            }
            Some(RemoteUpdate::Resync) => {
                self.screen.start_over();
                Ok(())
            }
            Some(RemoteUpdate::Metadata(metadata)) => {
                self.tell(Told::Metadata(metadata)).await;
                Ok(())
            }
            Some(RemoteUpdate::Stalled(stalled)) => {
                self.tell(Told::Stalled(stalled)).await;
                Ok(())
            }
            Some(RemoteUpdate::WordsLost(carried)) => {
                self.tell(Told::WordsLost(carried)).await;
                Ok(())
            }
            Some(RemoteUpdate::Direct(direct)) => {
                self.tell(Told::Direct(direct)).await;
                Ok(())
            }
            Some(RemoteUpdate::File { sent, total }) => {
                self.file_progress(sent, total).await;
                Ok(())
            }
        };
        outcome.into()
    }

    async fn maintain(&mut self) -> Result<()> {
        if self.link.typing_is_over() {
            self.controls
                .refuse_words(&self.connection.typing, &reconnecting());
        }
        if self.link.lost_too_long() {
            self.controls.refuse_waiting(&reconnecting());
            self.refuse_held(&reconnecting());
        }
        self.screen.tend();
        if self.screen.may_look_again() {
            self.ask_for_screen().await?;
        }
        Ok(())
    }

    fn due(&self) -> Option<Instant> {
        let waits = self.controls.has_waiting() || !self.held.is_empty();
        let given_up = match self.link {
            Link::Lost { words, .. } if self.controls.words_since().is_some() => {
                Some(words.monotonic + RECONNECT_WAIT)
            }
            Link::Lost { since, .. } if waits => Some(since + RECONNECT_WAIT),
            _ => None,
        };
        let screen = self.screen.due(self.link == Link::Open);
        given_up
            .into_iter()
            .chain(screen)
            .chain(self.files.due())
            .min()
    }

    async fn turn(&mut self, mut timer: Pin<&mut tokio::time::Sleep>) -> Turn {
        let open = self.link == Link::Open;
        if open && *self.hidden.borrow() && self.is_idle() {
            self.pause().await;
            return Turn::Next;
        }
        if open {
            for work in std::mem::take(&mut self.held) {
                work(Ok(self));
            }
            self.controls
                .send_next(&self.screen, &self.host, &self.connection.typing);
        }
        self.send_next_file().await;
        let due = self.due();
        if let Some(at) = due
            && timer.deadline() != at
        {
            timer.as_mut().reset(at);
        }
        let outcome = tokio::select! {
            () = self.cancellation.cancelled() => return Turn::Stop(connection_lost()),
            answer = self.controls.answer() => self.controls.answered(answer),
            () = self.connection.typing.room(), if open && self.controls.waits_for_room(&self.connection.typing) => Ok(()),
            (file, result) = self.files.sent() => { self.file_sent(file, result).await; Ok(()) }
            update = self.connection.updates.recv(), if open => match self.update(update).await {
                Turn::Next => Ok(()),
                turn => return turn,
            },
            step = self.steps.recv() => match step {
                Some(step) => step(self).await,
                None => return Turn::Stop(connection_lost()),
            },
            () = self.screen.views().stirred() => {
                if self.screen.views().behind() {
                    self.wake().await;
                }
                Ok(())
            }
            () = self.screen.views().read_up(), if open && self.screen.reads_on() => Ok(()),
            Some(_) = self.carrying.next() => Ok(()),
            Ok(()) = self.hidden.changed() => Ok(()),
            () = timer, if due.is_some() => Ok(()),
        };
        match outcome {
            Ok(()) => self.maintain().await.into(),
            failed => failed.into(),
        }
    }

    pub(super) async fn run(mut self) {
        let timer = tokio::time::sleep_until(Instant::now());
        tokio::pin!(timer);
        let (reason, ended) = loop {
            if self.cancellation.is_cancelled() || self.link.is_lost() && self.is_unseen() {
                break (connection_lost(), None);
            }
            match self.turn(timer.as_mut()).await {
                Turn::Next => {}
                Turn::Failed(failure) => {
                    if let Some(reason) = self.interrupt(failure).await {
                        break (reason, None);
                    }
                }
                Turn::Stop(reason) => break (reason, None),
                Turn::Ended(end) => break (end.reason, Some(end.final_sequence)),
            }
        };
        self.cancellation.cancel();
        self.connection.disconnect();
        self.steps.close();
        self.screen.close(&reason, ended);
        self.stop_file(reason.clone()).await;
        self.files.refuse(None, &reason);
        self.controls.close(&self.connection.typing, &reason);
        self.refuse_held(&reason);
        self.tell(if ended.is_some() {
            Told::Ended
        } else {
            Told::Closed(reason)
        })
        .await;
    }
}
