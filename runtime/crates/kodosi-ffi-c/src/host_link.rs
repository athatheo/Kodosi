//! The way of a computer's app to its host, which is a process of its own and may start again.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use bytes::Bytes;
use kodosi_runtime::text;
use kodosi_runtime::{
    CommandEnvelope, Config, Error, WAITING_COMMANDS,
    local_host::{self, FromHost, TerminalFrame},
    protocol::ClientKind,
    terminal,
    text::Text,
};
use tokio::{
    sync::{
        mpsc::{self, error::TrySendError},
        oneshot,
    },
    time::Instant,
};
use uuid::Uuid;

use super::{
    KODOSI_FFI_BUSY, KODOSI_FFI_OK, KODOSI_FFI_RUNTIME_STOPPED, KODOSI_FFI_SESSION_NOT_FOUND,
    KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED, STOP_BUDGET,
    callbacks::{State, lock},
    instance::{Done, Instance, code},
    pending::Pending,
    typing::Typing,
    video,
    views::View,
};

const VIDEO_QUEUE: usize = 4;
const RECONNECT_FIRST: Duration = Duration::from_millis(250);
const RECONNECT_LAST: Duration = Duration::from_secs(30);

fn lost() -> Text {
    text!("The Kodosi host stopped before it answered. Kodosi did not send the request again.")
}

/// Hands something to a task that must not hold up the app.
fn give<T>(queue: &mpsc::Sender<T>, item: T, closed: i32) -> Done {
    queue.try_send(item).map_err(|error| match error {
        TrySendError::Full(_) => KODOSI_FFI_BUSY,
        TrySendError::Closed(_) => closed,
    })
}

enum ToHost {
    Command(Box<CommandEnvelope>),
    Frame(Uuid, Bytes),
    QuietStop(Instant, oneshot::Sender<bool>),
}

#[derive(Clone)]
pub(super) struct Link {
    queue: Arc<Mutex<mpsc::Sender<ToHost>>>,
    pending: Arc<Pending>,
    root: PathBuf,
}

pub(super) struct Runner {
    client: local_host::Client,
    queue: mpsc::Receiver<ToHost>,
}

pub(super) struct Connected {
    controls: mpsc::Sender<Box<CommandEnvelope>>,
    typing: Arc<Typing>,
}

impl Link {
    pub(super) async fn open(config: &Config) -> Result<(Self, Runner), Error> {
        let client = local_host::connect_or_start(&config.data_root, ClientKind::App).await?;
        let (queue, receiver) = mpsc::channel(WAITING_COMMANDS);
        let link = Self {
            queue: Arc::new(Mutex::new(queue)),
            pending: Arc::default(),
            root: config.data_root.clone(),
        };
        Ok((
            link,
            Runner {
                client,
                queue: receiver,
            },
        ))
    }

    pub(super) async fn stop_if_quiet(&self) -> bool {
        let (reply, result) = oneshot::channel();
        let deadline = Instant::now() + STOP_BUDGET;
        if lock(&self.queue)
            .try_send(ToHost::QuietStop(deadline, reply))
            .is_err()
        {
            return false;
        }
        let accepted = result.await.unwrap_or(false);
        // The host has committed. Even if another process acquires the lock first,
        // do not force a second stop or restart the old host.
        if accepted && let Err(error) = local_host::wait_until_stopped(&self.root).await {
            tracing::warn!(%error, "the update did not see the host lock released");
        }
        accepted
    }

    pub(super) fn command(&self, envelope: CommandEnvelope) -> Done {
        self.pending.submit(envelope, |command| {
            let command = ToHost::Command(Box::new(command));
            give(&lock(&self.queue), command, KODOSI_FFI_RUNTIME_STOPPED)
        })
    }

    pub(super) fn frame(&self, pipe: Uuid, frame: Bytes) -> Done {
        let queue = lock(&self.queue);
        give(
            &queue,
            ToHost::Frame(pipe, frame),
            KODOSI_FFI_RUNTIME_STOPPED,
        )
    }

    pub(super) fn connect_terminal(
        &self,
        instance: &Instance,
        session: Uuid,
        view: Arc<View>,
    ) -> Done {
        let root = self.root.clone();
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            tokio::select! {
                biased;
                () = view.cancel.cancelled() => {}
                () = stream_terminal(&root, &state, session, &view) => {}
            }
            state.ended(&view);
        })
    }

    pub(super) fn watch_video(
        &self,
        instance: &Instance,
        pipe: Uuid,
        watch: Arc<video::Watch>,
    ) -> Done {
        let root = self.root.clone();
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            tokio::select! {
                biased;
                () = watch.cancel.cancelled() => {}
                () = keep_video(&root, &state, pipe, &watch) => {}
            }
            watch.retire();
        })
    }

    /// The host may stop and start again. That does not end the link.
    pub(super) fn stopped(&self) -> std::future::Pending<()> {
        std::future::pending()
    }

    pub(super) fn shutdown(&self) -> std::future::Ready<()> {
        std::future::ready(())
    }
}

impl Connected {
    pub(super) fn control(
        &self,
        _instance: &Instance,
        _view: &Arc<View>,
        envelope: CommandEnvelope,
    ) -> Done {
        let control = Box::new(envelope);
        give(&self.controls, control, KODOSI_FFI_SESSION_NOT_FOUND)
    }

    pub(super) fn input(&self, _instance: &Instance, bytes: &[u8]) -> Done {
        self.typing.put(bytes)
    }
}

impl Runner {
    pub(super) fn spawn(self, instance: &Instance) -> Done {
        let state = Arc::clone(&instance.state);
        let link = instance.link.clone();
        link.pending.monitor(instance)?;
        instance.spawn(async move {
            let cancel = state.cancel.clone();
            tokio::select! {
                biased;
                () = cancel.cancelled() => {}
                () = self.run(link, &state) => {}
            }
        })
    }

    async fn run(self, link: Link, state: &State) {
        let Self {
            mut client,
            mut queue,
        } = self;
        loop {
            if serve(client, queue, &link.pending, state).await {
                // Acknowledged updates retire this link. Reconnecting would start
                // another copy of the old host while the desktop is quitting.
                return;
            }
            link.pending.fail_all(state, &lost());
            client = reconnect(&link.root).await;
            let (sender, receiver) = mpsc::channel(WAITING_COMMANDS);
            *lock(&link.queue) = sender;
            queue = receiver;
        }
    }
}

async fn serve(
    mut client: local_host::Client,
    mut queue: mpsc::Receiver<ToHost>,
    pending: &Pending,
    state: &State,
) -> bool {
    for event in std::mem::take(&mut client.initial_events) {
        pending.deliver(state, event);
    }
    let (mut events, mut commands) = client.split();
    loop {
        let reading = async {
            loop {
                state.events.room().await;
                match events.next().await {
                    Ok(said) => receive(said, pending, state),
                    Err(error) => {
                        tracing::warn!(%error, "the connection to the Kodosi host closed; reconnecting");
                        return;
                    }
                }
            }
        };
        let writing = async {
            while let Some(request) = queue.recv().await {
                let command = match request {
                    ToHost::Command(command) => command,
                    ToHost::Frame(pipe, frame) => {
                        if let Err(error) = commands.frame(pipe, &frame).await {
                            tracing::warn!(%error, "could not write to the Kodosi host; reconnecting");
                            return None;
                        }
                        continue;
                    }
                    ToHost::QuietStop(deadline, reply) => return Some((deadline, reply)),
                };
                if !pending.waiting(&command) {
                    continue;
                }
                let request = command.command.request_id().to_owned();
                match commands.command(command).await {
                    Ok(()) => {}
                    Err(Error::Invalid(message)) => {
                        pending.fail(state, &request, Text::plain(message));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not write to the Kodosi host; reconnecting");
                        return None;
                    }
                }
            }
            None
        };
        let (deadline, reply) = tokio::select! {
            () = reading => return false,
            result = writing => match result {
                Some(reply) => reply,
                None => return false,
            },
        };
        if reply.is_closed() || Instant::now() >= deadline {
            continue;
        }
        // Preserve the command order and drain intervening events until this host
        // accepts or refuses. A refusal leaves the same link and UI in place.
        let stop = commands.stop_if_quiet(&mut events, |said| receive(said, pending, state));
        match tokio::time::timeout_at(deadline, stop).await {
            Ok(Ok(())) => {
                let _ = reply.send(true);
                return true;
            }
            Ok(Err(Error::HostBusy(_))) => {
                let _ = reply.send(false);
            }
            _ => return false,
        }
    }
}

fn receive(said: FromHost, pending: &Pending, state: &State) {
    match said {
        FromHost::Event { event } => pending.deliver(state, event),
        FromHost::Frame { pipe, frame } => state.tell(Some(pipe), frame),
        FromHost::Resync => {
            tracing::warn!(
                "the app fell behind the host's events, so answers in between may come late"
            );
        }
        FromHost::Stopping | FromHost::Rejected { .. } => {}
    }
}

async fn reconnect(root: &Path) -> local_host::Client {
    let mut delay = RECONNECT_FIRST;
    loop {
        match local_host::connect_or_start(root, ClientKind::App).await {
            Ok(client) => {
                tracing::info!("reconnected to the Kodosi host");
                return client;
            }
            Err(error) => {
                tracing::warn!(%error, "could not reconnect to the Kodosi host");
            }
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(RECONNECT_LAST);
    }
}

async fn stream_terminal(root: &Path, state: &State, session: Uuid, view: &View) {
    let mut client = match local_host::TerminalClient::connect(root, session, ClientKind::App).await
    {
        Ok(client) => client,
        Err(error) => {
            state.result(view, connect_code(&error));
            return;
        }
    };
    let shown = match local_host::read_terminal(&mut client.reader).await {
        Ok(TerminalFrame::Checkpoint { bytes, console, .. }) => {
            restore(state, view, bytes, console)
        }
        _ => false,
    };
    if !shown {
        state.result(view, KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED);
        return;
    }
    let (controls, mut asked) = mpsc::channel(WAITING_COMMANDS);
    let typing = Arc::new(Typing::default());
    *lock(&view.connected) = Some(Connected {
        controls,
        typing: Arc::clone(&typing),
    });
    state.result(view, KODOSI_FFI_OK);
    let local_host::TerminalClient {
        mut reader,
        mut writer,
    } = client;
    let reason = tokio::select! {
        closed = read_frames(&mut reader, state, view, &typing) => closed,
        () = write_frames(&mut writer, session, view, &mut asked, &typing) => text!("The connection was lost."),
    };
    state.closed(view, &reason);
}

async fn read_frames<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut local_host::FrameReader<R>,
    state: &State,
    view: &View,
    typing: &Typing,
) -> Text {
    loop {
        match local_host::read_terminal(reader).await {
            Err(error) => return error.text(),
            Ok(TerminalFrame::Data { bytes, .. }) => state.data(view, &bytes),
            Ok(TerminalFrame::Resize(resize)) => state.resized(view, resize),
            Ok(TerminalFrame::Checkpoint { bytes, console, .. }) => {
                if !restore(state, view, bytes, console) {
                    return Text::plain("the terminal snapshot could not be restored");
                }
            }
            Ok(TerminalFrame::Closed { reason, .. }) => return reason,
            Ok(TerminalFrame::Answer(answer)) => state.control(view, answer),
            Ok(TerminalFrame::InputAck(ack)) => {
                typing.confirmed();
                if !ack.accepted && !ack.ended && !ack.shown {
                    tracing::warn!(message = ?ack.message, "the terminal did not take the input");
                }
            }
        }
    }
}

async fn write_frames<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    session: Uuid,
    view: &View,
    asked: &mut mpsc::Receiver<Box<CommandEnvelope>>,
    typing: &Typing,
) {
    loop {
        let written = tokio::select! {
            () = view.refresh.notified() => local_host::write_refresh(writer).await,
            typed = typing.next() => local_host::write_input(writer, &typed).await,
            control = asked.recv() => match control {
                Some(control) => local_host::write_control(writer, &control).await,
                None => return,
            },
        };
        if let Err(error) = written {
            tracing::info!(%session, %error, "the terminal connection closed");
            return;
        }
    }
}

async fn keep_video(root: &Path, state: &Arc<State>, pipe: Uuid, watch: &Arc<video::Watch>) {
    let mut delay = RECONNECT_FIRST;
    loop {
        match local_host::VideoClient::connect(root, pipe).await {
            Ok(client) => {
                delay = RECONNECT_FIRST;
                stream_video(client, Arc::clone(state), watch).await;
                tracing::info!(%pipe, "the video connection ended, so the app connects again");
            }
            Err(Error::NotFound) => return,
            Err(error) => tracing::info!(%pipe, %error, "the app could not watch a video"),
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(RECONNECT_LAST);
    }
}

async fn stream_video(
    client: local_host::VideoClient,
    state: Arc<State>,
    watch: &Arc<video::Watch>,
) {
    let local_host::VideoClient {
        mut reader,
        mut writer,
    } = client;
    let (arrived, shown) = mpsc::channel(VIDEO_QUEUE);
    let (took, mut answers) = mpsc::channel(VIDEO_QUEUE);
    let reading = async move {
        while let Ok(next) = local_host::read_shown(&mut reader).await {
            if arrived.send(next).await.is_err() {
                return;
            }
        }
    };
    let writing = async move {
        while let Some(answer) = answers.recv().await {
            if local_host::write_took(&mut writer, answer).await.is_err() {
                return;
            }
        }
    };
    let carrying = async move {
        tokio::select! {
            () = reading => {}
            () = writing => {}
        }
    };
    tokio::join!(
        video::serve(state, Arc::clone(watch), shown, took),
        carrying
    );
}

fn restore(state: &State, view: &View, bytes: Bytes, console: bool) -> bool {
    terminal::Checkpoint::new(bytes, console)
        .is_ok_and(|checkpoint| state.checkpoint(view, &checkpoint))
}

fn connect_code(error: &Error) -> i32 {
    match error {
        Error::Io(_) => KODOSI_FFI_RUNTIME_STOPPED,
        error => code(error),
    }
}
