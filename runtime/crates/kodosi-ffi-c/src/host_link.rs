use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::atomic::AtomicU64,
};

use kodosi_runtime::{
    local_host::{self, TerminalFrame},
    protocol::ClientKind,
    text::Text,
};
use serde_json::{Value, json};
use tokio::sync::mpsc::{self, error::TrySendError};

use super::pending::Pending;
use super::{
    Arc, Bytes, CommandEnvelope, Config, Duration, Error, Instance, KODOSI_FFI_BUSY, KODOSI_FFI_OK,
    KODOSI_FFI_PAYLOAD_TOO_LARGE, KODOSI_FFI_RUNTIME_STOPPED, KODOSI_FFI_SESSION_NOT_FOUND,
    KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED, KodosiStartFailure, Mutex, Ordering, State,
    SubscriptionState, Uuid, code, lock, start_error, terminal, video,
};

const COMMAND_QUEUE: usize = 128;
const TERMINAL_QUEUE: usize = 64;
const VIDEO_QUEUE: usize = 4;
const RECONNECT_FIRST: Duration = Duration::from_millis(250);
const RECONNECT_LAST: Duration = Duration::from_secs(30);
fn lost() -> Text {
    kodosi_runtime::text!(
        "The Kodosi host stopped before it answered, and Kodosi did not send the request again."
    )
}

#[derive(Clone)]
pub(super) struct Link {
    queue: Arc<Mutex<mpsc::Sender<Box<CommandEnvelope>>>>,
    pending: Arc<Pending>,
    root: PathBuf,
}

pub(super) struct Runner {
    client: local_host::Client,
    queue: mpsc::Receiver<Box<CommandEnvelope>>,
}

pub(super) struct Connected {
    pub(super) incarnation: Uuid,
    outbox: mpsc::Sender<Outgoing>,
    unacknowledged: Arc<Mutex<Unacknowledged>>,
}

enum Outgoing {
    Input(Bytes),
    Control(Box<CommandEnvelope>),
}

#[derive(Default)]
struct Unacknowledged {
    bytes: usize,
    frames: VecDeque<usize>,
}

impl Link {
    pub(super) async fn open(
        config: &Config,
    ) -> std::result::Result<(Self, Runner), Box<KodosiStartFailure>> {
        let client = local_host::connect_or_start(&config.data_root, ClientKind::App)
            .await
            .map_err(|error| {
                tracing::error!(%error, "could not reach the Kodosi host");
                start_error(&error)
            })?;
        let (queue, receiver) = mpsc::channel(COMMAND_QUEUE);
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

    pub(super) fn command(&self, envelope: CommandEnvelope) -> i32 {
        self.pending.submit(envelope, |command| {
            match lock(&self.queue).try_send(Box::new(command)) {
                Ok(()) => KODOSI_FFI_OK,
                Err(TrySendError::Full(_)) => KODOSI_FFI_BUSY,
                Err(TrySendError::Closed(_)) => KODOSI_FFI_RUNTIME_STOPPED,
            }
        })
    }

    pub(super) fn connect_terminal(
        &self,
        instance: &Instance,
        session: Uuid,
        subscription: Arc<SubscriptionState>,
    ) -> bool {
        let root = self.root.clone();
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            tokio::select! {
                biased;
                () = subscription.cancel.cancelled() => {}
                () = stream_terminal(&root, &state, session, &subscription) => {}
            }
            subscription.retire();
            lock(&subscription.connected).take();
            state.remove(session, &subscription);
        })
    }
}

impl Link {
    pub(super) fn watch_video(
        &self,
        instance: &Instance,
        pipe: Uuid,
        watch: Arc<video::Watch>,
    ) -> bool {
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
}

pub(super) fn stopped(_: &Link) -> std::future::Pending<()> {
    std::future::pending()
}

pub(super) fn shutdown(_: &Link) -> std::future::Ready<()> {
    std::future::ready(())
}

impl Connected {
    pub(super) fn control(
        &self,
        _instance: &Instance,
        _subscription: &Arc<SubscriptionState>,
        envelope: CommandEnvelope,
    ) -> i32 {
        match self.outbox.try_send(Outgoing::Control(Box::new(envelope))) {
            Ok(()) => KODOSI_FFI_OK,
            Err(TrySendError::Full(_)) => KODOSI_FFI_BUSY,
            Err(TrySendError::Closed(_)) => KODOSI_FFI_SESSION_NOT_FOUND,
        }
    }

    pub(super) fn input(&self, _instance: &Instance, _session: Uuid, bytes: &[u8]) -> i32 {
        if bytes.len() > terminal::TERMINAL_INPUT_MAX_BYTES {
            return KODOSI_FFI_PAYLOAD_TOO_LARGE;
        }
        let mut waiting = lock(&self.unacknowledged);
        if waiting.bytes + bytes.len() > terminal::TERMINAL_INPUT_MAX_BYTES {
            return KODOSI_FFI_BUSY;
        }
        match self
            .outbox
            .try_send(Outgoing::Input(Bytes::copy_from_slice(bytes)))
        {
            Ok(()) => {
                waiting.bytes += bytes.len();
                waiting.frames.push_back(bytes.len());
                KODOSI_FFI_OK
            }
            Err(TrySendError::Full(_)) => KODOSI_FFI_BUSY,
            Err(TrySendError::Closed(_)) => KODOSI_FFI_SESSION_NOT_FOUND,
        }
    }
}

impl Runner {
    pub(super) fn spawn(self, instance: &Instance) -> bool {
        let state = Arc::clone(&instance.state);
        let link = instance.link.clone();
        link.pending.monitor(instance)
            && instance.spawn(async move {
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
            serve(client, queue, &link.pending, state).await;
            link.pending.fail_all(state, &json!(lost()));
            tracing::warn!("the Kodosi host stopped, so Kodosi starts it again");
            client = reconnect(&link.root).await;
            let (sender, receiver) = mpsc::channel(COMMAND_QUEUE);
            *lock(&link.queue) = sender;
            queue = receiver;
        }
    }
}

async fn serve(
    mut client: local_host::Client,
    mut queue: mpsc::Receiver<Box<CommandEnvelope>>,
    pending: &Pending,
    state: &State,
) {
    for event in std::mem::take(&mut client.initial_events) {
        pending.deliver(state, event);
    }
    let (mut events, mut commands) = client.split();
    let reading = async {
        loop {
            match events.next().await {
                Ok(frame) => receive(frame, pending, state),
                Err(error) => {
                    tracing::info!(%error, "the connection to the Kodosi host closed");
                    return;
                }
            }
        }
    };
    let writing = async {
        while let Some(command) = queue.recv().await {
            if !pending.waiting(&command) {
                continue;
            }
            let request = command.command.request_id().to_owned();
            match commands.command(command).await {
                Ok(()) => {}
                Err(Error::Invalid(message)) => {
                    pending.fail(state, &request, &json!(Text::plain(message)));
                }
                Err(error) => {
                    tracing::info!(%error, "a command did not reach the Kodosi host");
                    return;
                }
            }
        }
    };
    tokio::select! {
        () = reading => {},
        () = writing => {},
    }
}

fn receive(mut frame: Value, pending: &Pending, state: &State) {
    match frame.get("kind").and_then(Value::as_str) {
        Some("event") => {
            if let Some(event) = frame.get_mut("event") {
                pending.deliver(state, event.take());
            }
        }
        Some("rejected") => {
            if let (Some(request), Some(message)) = (
                frame.get("requestId").and_then(Value::as_str),
                frame.get("message"),
            ) {
                pending.fail(state, request, message);
            }
        }
        Some("resync") => {
            tracing::warn!(
                "the app fell behind the host's events, so answers in between may come late"
            );
        }
        _ => {}
    }
}

async fn reconnect(root: &Path) -> local_host::Client {
    let mut delay = RECONNECT_FIRST;
    loop {
        match local_host::connect_or_start(root, ClientKind::App).await {
            Ok(client) => return client,
            Err(error) => {
                tracing::warn!(%error, "could not start the Kodosi host again");
            }
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(RECONNECT_LAST);
    }
}

async fn stream_terminal(root: &Path, state: &State, session: Uuid, token: &SubscriptionState) {
    let mut client = match local_host::TerminalClient::connect(root, session, ClientKind::App).await
    {
        Ok(client) => client,
        Err(error) => {
            state.result(token, connect_code(&error));
            return;
        }
    };
    let restored = match local_host::read_terminal(&mut client.reader).await {
        Ok(TerminalFrame::Checkpoint {
            bytes,
            console,
            next_sequence,
        }) => restore(state, token, bytes, console, next_sequence).then_some(next_sequence),
        _ => None,
    };
    let Some(first) = restored else {
        state.result(token, KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED);
        return;
    };
    let next = AtomicU64::new(first);
    let (outbox, mut outgoing) = mpsc::channel(TERMINAL_QUEUE);
    let unacknowledged = Arc::new(Mutex::new(Unacknowledged::default()));
    *lock(&token.connected) = Some(Connected {
        incarnation: client.incarnation_id,
        outbox,
        unacknowledged: Arc::clone(&unacknowledged),
    });
    state.result(token, KODOSI_FFI_OK);
    let local_host::TerminalClient {
        mut reader,
        mut writer,
        ..
    } = client;
    let (reason, final_sequence) = tokio::select! {
        closed = read_frames(&mut reader, state, token, &next, &unacknowledged) => closed,
        () = write_frames(&mut writer, session, token, &mut outgoing) => (kodosi_runtime::text!("The connection to the session ended."), next.load(Ordering::Acquire)),
    };
    state.control(
        token,
        json!({"type":"term.closed","reason":reason,"finalSequence":final_sequence}),
    );
}

async fn read_frames<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut local_host::FrameReader<R>,
    state: &State,
    token: &SubscriptionState,
    next: &AtomicU64,
    unacknowledged: &Mutex<Unacknowledged>,
) -> (Text, u64) {
    loop {
        let frame = match local_host::read_terminal(reader).await {
            Ok(frame) => frame,
            Err(error) => return (error.text(), next.load(Ordering::Acquire)),
        };
        match frame {
            TerminalFrame::Data { bytes, sequence } => {
                next.store(sequence.saturating_add(1), Ordering::Release);
                state.data(token, sequence, &bytes);
            }
            TerminalFrame::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            } => state.control(
                token,
                json!({"type":"term.resize","rows":rows,"cols":cols,
                    "cellWidthPixels":cell.width,"cellHeightPixels":cell.height,"atSequence":at_sequence}),
            ),
            TerminalFrame::Checkpoint {
                bytes,
                console,
                next_sequence,
            } => {
                if !restore(state, token, bytes, console, next_sequence) {
                    return (
                        Text::plain("the terminal snapshot could not be restored"),
                        next.load(Ordering::Acquire),
                    );
                }
                next.store(next_sequence, Ordering::Release);
            }
            TerminalFrame::Closed {
                reason,
                final_sequence,
            } => return (reason, final_sequence),
            TerminalFrame::Answer(answer) => state.control(token, answer),
            TerminalFrame::InputAck {
                accepted,
                ended,
                shown,
                message,
            } => {
                {
                    let mut waiting = lock(unacknowledged);
                    if let Some(size) = waiting.frames.pop_front() {
                        waiting.bytes -= size;
                    }
                }
                if !accepted && !ended && !shown {
                    tracing::warn!(?message, "the terminal did not take the input");
                }
            }
        }
    }
}

async fn write_frames<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    session: Uuid,
    token: &SubscriptionState,
    outgoing: &mut mpsc::Receiver<Outgoing>,
) {
    loop {
        let written = tokio::select! {
            () = token.refresh.notified() => local_host::write_refresh(writer).await,
            item = outgoing.recv() => match item {
                Some(Outgoing::Input(bytes)) => local_host::write_input(writer, &bytes).await,
                Some(Outgoing::Control(command)) => local_host::write_control(writer, &command).await,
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

fn restore(
    state: &State,
    token: &SubscriptionState,
    bytes: Bytes,
    console: bool,
    next_sequence: u64,
) -> bool {
    terminal::Checkpoint::new(bytes, console)
        .is_ok_and(|checkpoint| state.checkpoint(token, &checkpoint, next_sequence))
}

fn connect_code(error: &Error) -> i32 {
    match error {
        Error::Io(_) => KODOSI_FFI_RUNTIME_STOPPED,
        error => code(error),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_app_connects_to_the_host_as_the_app() {
        let storage = tempfile::tempdir().unwrap();
        let root = kodosi_os::fs::canonicalize(storage.path()).unwrap();
        let (home, data_root) = (root.join("home"), root.join("core"));
        for folder in [&home, &data_root] {
            kodosi_os::fs::create_private_dir(folder).unwrap();
        }
        let config = Config {
            data_root,
            preferences: Some(root.join("preferences.ini")),
            home,
            initial_shell: None,
            backend_url: "http://127.0.0.1:1".parse().unwrap(),
            oidc_issuer: "http://127.0.0.1:1".to_owned(),
            oidc_client_id: "kodosi-test".to_owned(),
            oidc_scopes: vec!["openid".to_owned()],
            secret_service: "kodosi.isolated".to_owned(),
            isolated: true,
            host: kodosi_runtime::HostKind::Background,
        };
        let host = kodosi_runtime::start(config.clone()).await.unwrap();
        let answer = async {
            let (_link, mut runner) = Link::open(&config).await.ok().unwrap();
            let scope = runner.client.initial_events[0].clone();
            let request = Uuid::now_v7().to_string();
            runner
                .client
                .command(json!({"type":"sharing.answer","requestId":request,"approvalId":Uuid::now_v7(),
                    "allow":false,"accountUserId":scope["accountUserId"],"accountEpoch":scope["accountEpoch"]}))
                .await
                .unwrap();
            loop {
                let frame = runner.client.next().await.unwrap();
                if frame["event"]["requestId"] == request.as_str() {
                    break frame["event"].clone();
                }
            }
        };
        assert_eq!(
            answer.await["message"],
            "Only the Kodosi app can allow sharing.",
            "an unclaimed link cannot answer sharing questions"
        );
        #[cfg(target_os = "macos")]
        {
            let claim = local_host::claim_app(&config.data_root).unwrap().unwrap();
            let app = local_host::serve_activations(claim, |_| true)
                .await
                .unwrap();
            let (_link, mut runner) = Link::open(&config).await.ok().unwrap();
            let scope = runner.client.initial_events[0].clone();
            let request = Uuid::now_v7().to_string();
            runner
                .client
                .command(json!({"type":"sharing.answer","requestId":request,"approvalId":Uuid::now_v7(),
                    "allow":false,"accountUserId":scope["accountUserId"],"accountEpoch":scope["accountEpoch"]}))
                .await
                .unwrap();
            let heard = loop {
                let frame = runner.client.next().await.unwrap();
                if frame["event"]["requestId"] == request.as_str() {
                    break frame["event"].clone();
                }
            };
            assert_eq!(
                heard["message"], "This request has already ended.",
                "the host takes the answers of the verified app link"
            );
            app.shutdown().await;
        }
        host.shutdown().await;
        drop(host);
    }
}
