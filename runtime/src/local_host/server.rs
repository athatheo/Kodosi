//! The side of the host: it lets apps and commands in, and serves each until it leaves.

use std::{
    fs::File,
    io,
    mem::DropGuard,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use futures_util::{StreamExt as _, stream::FuturesOrdered};
use kodosi_os::ipc::Stream;
use serde_json::Value;
use tokio::{
    io::AsyncWrite,
    sync::{OwnedSemaphorePermit, Semaphore, broadcast, watch},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    ClientRequest, FromHost, HELLO_TIMEOUT, Hello, HostDescription, LOCK_RETRY, LOCK_WAIT,
    MAX_CONNECTIONS, VERSION, Welcome, desktop,
    framing::{
        CONTROL, Control, FrameReader, INPUT, PIPE_FRAME_MAX, REFRESH, RESIZE, Said, control_frame,
        input_ack_frame, read_frame, read_json, read_said, read_took, write_checkpoint, write_data,
        write_frame, write_json, write_pipe, write_shown,
    },
    local_sessions,
};
use crate::{
    Command, CommandEnvelope, Direct, Error, Event, EventBody, Result, RuntimeHandle, config,
    protocol::ClientKind,
    terminal::{ControlFrame, Frame, Subscription},
    text::Text,
};

const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

/// Serve until this handle is released. `shutdown` also waits for completion.
pub struct LocalServer {
    running: tokio_util::sync::DropGuard,
    task: tokio::task::JoinHandle<()>,
}

impl LocalServer {
    pub(super) fn start<F: Future<Output = ()> + Send + 'static>(
        serve: impl FnOnce(CancellationToken) -> F,
    ) -> Self {
        let stop = CancellationToken::new();
        let task = tokio::spawn(serve(stop.clone()));
        Self {
            running: stop.drop_guard(),
            task,
        }
    }

    pub async fn shutdown(self) {
        drop(self.running);
        drop(self.task.await);
    }
}

/// An endpoint of this data folder that lets in a number of clients at the same time.
pub(super) struct Door {
    listener: kodosi_os::ipc::Listener,
    role: &'static str,
    places: Arc<Semaphore>,
    failure: crate::diagnostics::Repeats,
}

impl Door {
    pub(super) async fn open(root: &Path, role: &'static str, places: usize) -> Result<Self> {
        let endpoint = role_endpoint(root, role)?;
        let listener = kodosi_os::ipc::Listener::bind(&endpoint).await;
        let listener = listener.map_err(|error| match error.kind() {
            io::ErrorKind::AddrInUse => Error::HostBusy(Text::plain(format!(
                "another Kodosi {role} owns this endpoint"
            ))),
            _ => local_error(error),
        })?;
        Ok(Self {
            listener,
            role,
            places: Arc::new(Semaphore::new(places)),
            failure: crate::diagnostics::Repeats::new(),
        })
    }

    /// The next client that there is a place for. The others find the door closed again.
    pub(super) async fn client(&mut self) -> (Stream, OwnedSemaphorePermit) {
        loop {
            match self.listener.accept().await {
                Ok(stream) => {
                    self.failure.worked();
                    if let Ok(place) = Arc::clone(&self.places).try_acquire_owned() {
                        return (stream, place);
                    }
                }
                Err(error) => {
                    if self.failure.new_failure(&error) {
                        tracing::warn!(%error, endpoint = self.role, "a local endpoint could not accept a client; it tries again");
                    }
                    tokio::time::sleep(ACCEPT_AGAIN).await;
                }
            }
        }
    }
}

pub(super) fn endpoint(root: &Path) -> Result<kodosi_os::ipc::Endpoint> {
    role_endpoint(root, "host")
}

pub(super) fn role_endpoint(root: &Path, role: &str) -> Result<kodosi_os::ipc::Endpoint> {
    Ok(kodosi_os::ipc::Endpoint::new(
        &config::namespace(root),
        role,
    )?)
}

pub(super) fn lock_root(root: &Path) -> Result<File> {
    let file = kodosi_os::fs::open_private(&root.join("host.lock")).map_err(local_error)?;
    file.try_lock().map_err(|error| {
        Error::HostBusy(Text::plain(format!(
            "Kodosi is already running for this data root: {error}"
        )))
    })?;
    Ok(file)
}

pub(super) fn local_error(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied => {
            Error::Invalid(error.to_string())
        }
        _ => error.into(),
    }
}

pub struct HostLock {
    _file: File,
    root: PathBuf,
}

pub async fn lock_data_root(root: &Path) -> Result<HostLock> {
    let root = kodosi_os::fs::canonicalize(root)?;
    let socket = endpoint(&root)?;
    let deadline = tokio::time::Instant::now() + LOCK_WAIT;
    loop {
        match lock_root(&root) {
            Ok(file) => return Ok(HostLock { _file: file, root }),
            Err(Error::HostBusy(message)) => {
                let live = kodosi_os::ipc::connect(&socket).await.is_ok();
                if live || tokio::time::Instant::now() >= deadline {
                    return Err(Error::HostBusy(message));
                }
                tokio::time::sleep(LOCK_RETRY).await;
            }
            Err(error) => return Err(error),
        }
    }
}

pub async fn serve(
    runtime: RuntimeHandle,
    lock: &HostLock,
    host: HostDescription,
    clients: watch::Sender<usize>,
) -> Result<LocalServer> {
    let root = lock.root.clone();
    let mut door = Door::open(&root, "host", MAX_CONNECTIONS).await?;
    let clients = Arc::new(clients);
    Ok(LocalServer::start(|stop| async move {
        let identity = config::root_identity(&root);
        let mut connections = JoinSet::new();
        loop {
            let (stream, place) = tokio::select! {
                biased;
                () = stop.cancelled() => break,
                client = door.client() => client,
                _ = connections.join_next(), if !connections.is_empty() => continue,
            };
            clients.send_modify(|count| *count += 1);
            let counted = DropGuard::new(Arc::clone(&clients), |clients| {
                clients.send_modify(|count| *count = count.saturating_sub(1));
            });
            let (runtime, folder) = (runtime.clone(), root.clone());
            let (identity, cancel) = (identity.clone(), stop.child_token());
            connections.spawn(async move {
                let _held = (place, counted);
                let served =
                    serve_connection(stream, runtime, identity, cancel.clone(), host, &folder);
                if let Some(Err(error)) = cancel.run_until_cancelled(served).await {
                    tracing::debug!(%error, "local client disconnected");
                }
            });
        }
        while connections.join_next().await.is_some() {}
    }))
}

async fn serve_connection(
    mut stream: Stream,
    runtime: RuntimeHandle,
    root: String,
    cancel: CancellationToken,
    host: HostDescription,
    folder: &Path,
) -> Result<()> {
    let hello: Hello =
        tokio::time::timeout(HELLO_TIMEOUT, read_json(&mut FrameReader::new(&mut stream)))
            .await
            .map_err(|_| Error::Invalid("local handshake timed out".into()))??;
    if hello.root != root {
        let refusal = Welcome::refusal("local runtime data-root mismatch");
        return write_json(&mut stream, &refusal).await;
    }
    if hello.version != VERSION {
        let refusal = Welcome {
            host: Some(host),
            terminals: local_sessions(&runtime.snapshot().await?),
            ..Welcome::refusal("local runtime protocol mismatch")
        };
        write_json(&mut stream, &refusal).await?;
        let request = tokio::time::timeout(
            HELLO_TIMEOUT,
            read_json::<_, ClientRequest>(&mut FrameReader::new(&mut stream)),
        )
        .await;
        if let Ok(Ok(ClientRequest::Stop { force, update })) = request {
            stop(&mut stream, &runtime, force, update).await?;
        }
        return Ok(());
    }
    if let Some(pipe) = hello.pipe {
        return serve_video(stream, &runtime, pipe, cancel).await;
    }
    let Some(session) = hello.session_id else {
        let pid = kodosi_os::ipc::peer_pid(&stream);
        let caller = pid.and_then(kodosi_os::process::Identity::of);
        // What only the app may ask, the runtime decides by this proof and not by what the client says.
        let client = match hello.client {
            ClientKind::App if desktop::belongs_to(folder, pid, "app").await => {
                crate::text::set_language(crate::text::Language::of(&hello.language));
                ClientKind::App
            }
            _ => ClientKind::Command,
        };
        let runtime = runtime.command_client(client.into());
        return serve_commands(stream, runtime, cancel, host, caller).await;
    };
    let subscription = tokio::select! {
        biased;
        () = cancel.cancelled() => return Ok(()),
        result = runtime.subscribe_terminal(session) => result,
    };
    let subscription = match subscription {
        Ok(value) => value,
        Err(error) => return write_json(&mut stream, &Welcome::refused(&error)).await,
    };
    let welcome = Welcome {
        version: VERSION,
        ..Welcome::default()
    };
    write_json(&mut stream, &welcome).await?;
    serve_terminal(stream, runtime, session, subscription, cancel).await
}

async fn stop<W: AsyncWrite + Unpin + Send>(
    writer: &mut W,
    runtime: &RuntimeHandle,
    force: bool,
    update: bool,
) -> Result<bool> {
    match runtime.request_host_stop(force, update).await {
        Ok(commit) => {
            write_json(writer, &FromHost::<()>::Stopping).await?;
            let _ = commit.send(());
            Ok(true)
        }
        Err(error) => {
            let message = error.text();
            write_json(writer, &FromHost::<()>::Rejected { message }).await?;
            Ok(false)
        }
    }
}

/// One client that hears the events. The last of them says which account it knows.
struct Hearer<W> {
    writer: W,
    account: (Option<String>, u64),
}

fn account_of(event: &Event) -> (Option<String>, u64) {
    (event.account_user_id.clone(), event.account_epoch)
}

impl<W: AsyncWrite + Unpin + Send> Hearer<W> {
    async fn hear(&mut self, event: &Event) -> Result<()> {
        self.account = account_of(event);
        write_json(&mut self.writer, &FromHost::Event { event }).await
    }

    /// Answers a command that did not reach the runtime.
    async fn refuse(&mut self, request: &str, operation: &str, error: &Error) -> Result<()> {
        let (account_user_id, account_epoch) = self.account.clone();
        self.hear(&Event {
            account_user_id,
            account_epoch,
            event: EventBody::failed(request, operation, error.text(), None),
            recipient: None,
        })
        .await
    }
}

async fn serve_commands(
    mut stream: Stream,
    runtime: RuntimeHandle,
    cancel: CancellationToken,
    host: HostDescription,
    caller: Option<kodosi_os::process::Identity>,
) -> Result<()> {
    let (snapshot, mut events) = runtime.observe().await?;
    let mut direct = runtime.direct().await?;
    let initial = snapshot
        .iter()
        .map(serde_json::to_value)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let welcome = Welcome {
        version: VERSION,
        terminals: local_sessions(&snapshot),
        events: initial,
        host: Some(host),
        ..Welcome::default()
    };
    write_json(&mut stream, &welcome).await?;
    let (reader, writer) = tokio::io::split(stream);
    let mut reader = FrameReader::up_to(PIPE_FRAME_MAX, reader);
    let mut client = Hearer {
        writer,
        account: snapshot.last().map(account_of).unwrap_or_default(),
    };
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(()),
            said = read_said(&mut reader, crate::limits::MAX_COMMAND_BYTES) => match said? {
                Said::Frame(pipe, frame) => runtime.send_frame(pipe, frame).await,
                Said::Json(ClientRequest::Command { mut command }) => {
                    let request = command.command.request_id().to_owned();
                    let operation = command.command.operation();
                    if let Command::CanvasDesktop { caller: peer, .. } = &mut command.command {
                        *peer = caller;
                    }
                    if let Err(error) = runtime.send(*command).await
                        && crate::protocol::answers(operation)
                    {
                        client.refuse(&request, operation, &error).await?;
                    }
                }
                Said::Json(ClientRequest::Stop { force, update }) => {
                    if stop(&mut client.writer, &runtime, force, update).await? {
                        return Ok(());
                    }
                }
            },
            event = events.recv() => match event {
                Ok(event) if event.reaches(runtime.client()) => client.hear(&event).await?,
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "a client fell behind the host's events, so it starts again from a snapshot");
                    write_json(&mut client.writer, &FromHost::<()>::Resync).await?;
                    let (snapshot, receiver) = runtime.observe().await?;
                    events = receiver;
                    for event in snapshot {
                        client.hear(&event).await?;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            },
            direct = direct.recv() => match direct {
                Some(Direct::Event(event)) => client.hear(&event).await?,
                Some(Direct::Frame(pipe, frame)) => {
                    write_pipe(&mut client.writer, pipe, &frame).await?;
                }
                None => return Ok(()),
            },
        }
    }
}

async fn serve_video(
    mut stream: Stream,
    runtime: &RuntimeHandle,
    pipe: Uuid,
    cancel: CancellationToken,
) -> Result<()> {
    let watch = match runtime.watch_video(pipe).await {
        Ok(watch) => watch,
        Err(error) => return write_json(&mut stream, &Welcome::refused(&error)).await,
    };
    write_json(
        &mut stream,
        &Welcome {
            version: VERSION,
            ..Welcome::default()
        },
    )
    .await?;
    let crate::video::VideoWatch { mut shown, took } = watch;
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = FrameReader::new(reader);
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(()),
            answer = read_took(&mut reader) => {
                if took.send(answer?).await.is_err() {
                    return Ok(());
                }
            }
            next = shown.recv() => match next {
                Some(next) => write_shown(&mut writer, &next).await?,
                None => return Ok(()),
            },
        }
    }
}

async fn serve_terminal(
    stream: Stream,
    runtime: RuntimeHandle,
    session: Uuid,
    mut subscription: Subscription,
    cancel: CancellationToken,
) -> Result<()> {
    const PENDING: usize = 32;
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = FrameReader::new(reader);
    write_checkpoint(
        &mut writer,
        &subscription.checkpoint,
        subscription.next_sequence,
    )
    .await?;
    let incarnation = subscription.incarnation_id;
    let connection = subscription.connection_id;
    // Writes run together. The app releases their byte counts in send order.
    let mut inputs = FuturesOrdered::new();
    let mut controls = FuturesOrdered::new();
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(()),
            Some(taken) = inputs.next() => {
                write_frame(&mut writer, &input_ack_frame(&taken)?).await?;
            }
            Some(answer) = controls.next() => {
                let answer: Result<Option<Value>> = answer;
                if let Some(answer) = answer? {
                    write_frame(&mut writer, &control_frame(&answer)?).await?;
                }
            }
            frame = read_frame(&mut reader), if inputs.len() < PENDING && controls.len() < PENDING => {
                let bytes = Bytes::from(frame?);
                let handle = runtime.clone();
                match *bytes {
                    [INPUT, ..] => inputs.push_back(async move {
                        handle.write_input(session, incarnation, connection, bytes.slice(1..)).await
                    }),
                    [CONTROL, ref command @ ..] => {
                        let command: CommandEnvelope = serde_json::from_slice(command)?;
                        controls.push_back(async move { handle.terminal_control(command, connection).await });
                    }
                    [REFRESH] => subscription.start_over(),
                    [RESIZE, c1, c2, r1, r2] => {
                        let (cols, rows) = (u16::from_be_bytes([c1, c2]), u16::from_be_bytes([r1, r2]));
                        if let Err(error) = runtime.resize(session, incarnation, connection, cols, rows).await {
                            tracing::warn!(%session, %error, "terminal view resize was not applied");
                        }
                    }
                    _ => return Err(Error::Invalid("unsupported terminal input frame".into())),
                }
            }
            frame = subscription.recv() => match frame? {
                Some(Frame::Data(output)) => {
                    write_data(&mut writer, output.sequence, &output.bytes).await?;
                }
                Some(Frame::Control(ControlFrame::Resize(size))) => {
                    write_frame(&mut writer, &control_frame(&Control::Resize(size))?).await?;
                }
                Some(Frame::Control(ControlFrame::Snapshot { checkpoint, next_sequence })) => {
                    write_checkpoint(&mut writer, &checkpoint, next_sequence).await?;
                }
                Some(Frame::Control(ControlFrame::Closed { reason, final_sequence })) => {
                    let closed = Control::Closed { reason, final_sequence };
                    write_frame(&mut writer, &control_frame(&closed)?).await?;
                    return Ok(());
                }
                None => return Ok(()),
            },
        }
    }
}
