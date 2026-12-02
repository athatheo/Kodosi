use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    sync::{Semaphore, mpsc, oneshot, watch},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    claude, http,
    mention::{Peer, Peers},
    room::{Asked, ChatHandle, Job},
};

const ROLE: &str = "agents";
/// Long-poll timeout; kept below the agent link client's 30-second request timeout.
const HOLD: Duration = Duration::from_secs(20);
const MOST_CONNECTIONS: usize = 256;
const MOST_EVENTS: usize = 4096;
const MOST_NAME: usize = 64;
const MOST_KEPT: usize = 9 * 1024 * 1024;

type Rooms = Arc<Mutex<HashMap<Uuid, mpsc::WeakSender<Job>>>>;
type Variables = Vec<(&'static str, String)>;

pub(crate) struct SessionChat {
    pub(crate) handle: ChatHandle,
    /// Environment variables passed to the terminal so agents know where to report.
    pub(crate) variables: Variables,
}

impl SessionChat {
    #[cfg(test)]
    pub(crate) fn alone() -> Self {
        Self {
            handle: ChatHandle::spawn(String::new(), None, None, None),
            variables: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Links {
    rooms: Rooms,
    peers: Arc<watch::Sender<Peers>>,
    /// The folder of the pictures that the chats of this computer's sessions show.
    pictures: Option<Arc<Path>>,
    addresses: Arc<[(&'static str, String)]>,
    codex: Option<CodexAddresses>,
    _served: Arc<tokio_util::sync::DropGuard>,
}

#[derive(Clone)]
struct CodexAddresses {
    namespace: Arc<str>,
    stop: CancellationToken,
}

impl Links {
    pub(crate) async fn serve(root: &Path) -> Self {
        let rooms = Rooms::default();
        let stop = CancellationToken::new();
        let pictures: Arc<Path> = crate::terminal::pictures_root(root).into();
        let (addresses, codex) = match listen(
            root,
            Arc::clone(&rooms),
            Arc::clone(&pictures),
            stop.clone(),
        )
        .await
        {
            Ok((addresses, namespace)) => (addresses, CodexAddresses::new(namespace, &stop)),
            Err(error) => {
                tracing::warn!(%error, "agents cannot report to the chats of their sessions");
                (Vec::new(), None)
            }
        };
        Self {
            rooms,
            peers: Arc::new(watch::Sender::new(Peers::default())),
            pictures: Some(pictures),
            addresses: addresses.into(),
            codex,
            _served: Arc::new(stop.drop_guard()),
        }
    }

    #[cfg(test)]
    pub(crate) fn unserved() -> Self {
        let stop = CancellationToken::new();
        Self {
            rooms: Rooms::default(),
            peers: Arc::new(watch::Sender::new(Peers::default())),
            pictures: None,
            addresses: Arc::new([]),
            codex: None,
            _served: Arc::new(stop.drop_guard()),
        }
    }

    /// The chat of `session`, which keeps the files of its messages in `files`.
    pub(crate) fn room(&self, session: Uuid, files: PathBuf) -> SessionChat {
        let pictures = self
            .pictures
            .as_ref()
            .map(|pictures| pictures.join(session.to_string()));
        let handle = ChatHandle::spawn(
            session.to_string(),
            Some(self.peers.subscribe()),
            Some(files),
            pictures.clone(),
        );
        {
            let mut rooms = self.rooms.lock().unwrap_or_else(PoisonError::into_inner);
            rooms.retain(|_, room| room.upgrade().is_some());
            rooms.insert(session, handle.jobs());
        }
        let codex = self
            .codex
            .as_ref()
            .and_then(|codex| codex.serve(session, &handle, pictures))
            .map(|address| (super::CODEX_VARIABLE, address));
        SessionChat {
            variables: self.addresses.iter().cloned().chain(codex).collect(),
            handle,
        }
    }

    /// Gives the chat of each session the agents that its agent can reach: those of the other
    /// sessions that this computer lists.
    pub(crate) fn reach(&self, peers: Vec<Peer>) {
        self.peers.send_if_modified(|known| {
            let changed = **known != peers;
            if changed {
                *known = Arc::new(peers);
            }
            changed
        });
    }

    /// Returns the common address prefix shared by all per-session Codex servers.
    pub(crate) fn codex_servers(&self) -> Option<String> {
        let folder = kodosi_os::ipc::private_dir(&self.codex.as_ref()?.namespace).ok()?;
        super::codex_link::address(&folder.join(super::codex_link::NAME))
    }
}

impl CodexAddresses {
    /// Probes once with a dummy UUID to verify socket paths fit within OS path-length limits,
    /// since every session produces endpoints of the same length.
    fn new(namespace: Arc<str>, stop: &CancellationToken) -> Option<Self> {
        Self::endpoints(&namespace, Uuid::max())?;
        Some(Self {
            namespace,
            stop: stop.clone(),
        })
    }

    fn serve(&self, session: Uuid, chat: &ChatHandle, pictures: Option<PathBuf>) -> Option<String> {
        let (endpoint, server) = Self::endpoints(&self.namespace, session)?;
        let address = super::codex_link::address(endpoint.address())?;
        tokio::spawn(super::codex_link::serve(
            endpoint,
            server.address().to_owned(),
            chat.jobs(),
            chat.linked(),
            self.stop.clone(),
            pictures,
        ));
        Some(address)
    }

    /// Returns the proxy and server socket endpoints for a session's Codex server.
    /// Uses the trailing 16 hex chars of the UUID v7 (the random suffix) to stay within
    /// Unix socket path length limits.
    fn endpoints(
        namespace: &str,
        session: Uuid,
    ) -> Option<(kodosi_os::ipc::Endpoint, kodosi_os::ipc::Endpoint)> {
        let name = session.simple().to_string();
        let name = &name[name.len() - 16..];
        let start = super::codex_link::NAME;
        Some((
            kodosi_os::ipc::Endpoint::socket_file(namespace, &format!("{start}{name}")).ok()?,
            kodosi_os::ipc::Endpoint::socket_file(namespace, &format!("{start}{name}-s")).ok()?,
        ))
    }
}

async fn listen(
    root: &Path,
    rooms: Rooms,
    pictures: Arc<Path>,
    stop: CancellationToken,
) -> std::io::Result<(Variables, Arc<str>)> {
    let root = kodosi_os::fs::canonicalize(root)?;
    let namespace = crate::local_host::namespace(&root);
    let slots = Arc::new(Semaphore::new(MOST_CONNECTIONS));
    let mut addresses = Vec::new();
    for (variable, endpoint) in endpoints(&namespace)? {
        let address = endpoint
            .address()
            .to_str()
            .ok_or_else(|| std::io::Error::other("the address of the agents' links is not UTF-8"))?
            .to_owned();
        let listener = kodosi_os::ipc::Listener::bind(&endpoint).await?;
        tokio::spawn(accept(
            listener,
            Arc::clone(&rooms),
            Arc::clone(&pictures),
            Arc::clone(&slots),
            stop.clone(),
        ));
        addresses.push((variable, address));
    }
    // Binding succeeded, so this host owns the namespace and any remaining Codex servers are
    // orphans from a previous host.
    #[cfg(unix)]
    if let Ok(folder) = kodosi_os::ipc::private_dir(&namespace) {
        super::codex_link::end_left_servers(&folder).await;
    }
    Ok((addresses, namespace.into()))
}

/// Claude Code's link uses a Unix socket file, while Node-based links on Windows require
/// a named pipe for local IPC.
fn endpoints(namespace: &str) -> std::io::Result<Vec<(&'static str, kodosi_os::ipc::Endpoint)>> {
    let mut endpoints = vec![(
        super::LINK_VARIABLE,
        kodosi_os::ipc::Endpoint::socket_file(namespace, ROLE)?,
    )];
    if cfg!(windows) {
        endpoints.push((
            super::PIPE_VARIABLE,
            kodosi_os::ipc::Endpoint::new(namespace, ROLE)?,
        ));
    }
    Ok(endpoints)
}

async fn accept(
    mut listener: kodosi_os::ipc::Listener,
    rooms: Rooms,
    pictures: Arc<Path>,
    slots: Arc<Semaphore>,
    stop: CancellationToken,
) {
    loop {
        let stream = tokio::select! {
            () = stop.cancelled() => return,
            accepted = listener.accept() => match accepted {
                Ok(stream) => stream,
                Err(error) => {
                    tracing::warn!(%error, "the endpoint of the agents' links closed");
                    return;
                }
            },
        };
        let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
            continue;
        };
        let (rooms, pictures, stop) = (Arc::clone(&rooms), Arc::clone(&pictures), stop.clone());
        tokio::spawn(async move {
            let _slot = slot;
            tokio::select! {
                () = stop.cancelled() => {}
                () = connection(stream, rooms, pictures) => {}
            }
        });
    }
}

async fn connection(mut stream: kodosi_os::ipc::Stream, rooms: Rooms, pictures: Arc<Path>) {
    let peer = stream.peer_pid();
    let mut kept = Vec::new();
    while let Ok(Some(request)) = http::read(&mut stream, &mut kept).await {
        let Some((status, body)) =
            respond(&mut stream, &mut kept, &rooms, &pictures, peer, request).await
        else {
            return;
        };
        let body = body.map_or_default(|body| body.to_string());
        if http::answer(&mut stream, status, body.as_bytes())
            .await
            .is_err()
        {
            return;
        }
    }
}

/// Handles one HTTP request, returning `None` if the peer disconnected while waiting.
async fn respond(
    stream: &mut kodosi_os::ipc::Stream,
    kept: &mut Vec<u8>,
    rooms: &Rooms,
    pictures: &Path,
    peer: Option<u32>,
    request: http::Request,
) -> Option<(u16, Option<Value>)> {
    let Ok(mut body) = serde_json::from_slice::<Value>(&request.body) else {
        return Some((400, None));
    };
    if body.get("v").and_then(Value::as_u64) != Some(claude::VERSION) {
        return Some((409, None));
    }
    let name = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty() && name.len() <= MOST_NAME)
            .map(str::to_owned)
    };
    let session = name("terminal").and_then(|session| Uuid::parse_str(&session).ok());
    let room = session.and_then(|session| {
        let rooms = rooms.lock().unwrap_or_else(PoisonError::into_inner);
        rooms.get(&session).and_then(mpsc::WeakSender::upgrade)
    });
    let (Some(session), Some(room), Some(link)) = (session, room, name("link")) else {
        return Some((404, None));
    };
    Some(match request.path.as_str() {
        "/v1/events" => {
            let Some(Value::Array(mut events)) = body.get_mut("events").map(Value::take) else {
                return Some((400, None));
            };
            events.truncate(MOST_EVENTS);
            started_with(&mut events, peer);
            if events.iter().any(super::pictures::carries) {
                let folder = pictures.join(session.to_string());
                events = tokio::task::spawn_blocking(move || {
                    super::pictures::take(&mut events, &folder);
                    events
                })
                .await
                .unwrap_or_default();
            }
            let (reply, heard) = oneshot::channel();
            let job = Job::Events {
                link,
                batch: body
                    .get("batch")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
                events,
                process_session: peer.and_then(process_session_of),
                reply,
            };
            if room.send(job).await.is_ok() && heard.await == Ok(true) {
                (204, None)
            } else {
                (410, None)
            }
        }
        "/v1/conversation" => {
            let job = Job::AppShows {
                conversation: name("conversation"),
                process_session: peer.and_then(process_session_of),
            };
            if room.send(job).await.is_ok() {
                (204, None)
            } else {
                (404, None)
            }
        }
        "/v1/ask" => {
            let Some(ask) = name("ask") else {
                return Some((400, None));
            };
            let (reply, asked) = oneshot::channel();
            if room.send(Job::Ask { link, ask, reply }).await.is_err() {
                return Some((404, None));
            }
            match wait(stream, kept, asked).await? {
                Some(Asked::Decision(decision)) => (200, Some(json!({"decision": decision}))),
                Some(Asked::Closed) => (200, Some(json!({"closed": true}))),
                None => (204, None),
            }
        }
        "/v1/next" => {
            let (reply, next) = oneshot::channel();
            let job = Job::Next {
                link: link.clone(),
                reply,
            };
            if room.send(job).await.is_err() {
                return Some((404, None));
            }
            match wait(stream, kept, next).await {
                Some(Some(Some(commands))) => (200, Some(json!({"commands": commands}))),
                Some(Some(None)) => (410, None),
                Some(None) => (204, None),
                None => {
                    drop(room.send(Job::Gone { link }).await);
                    return None;
                }
            }
        }
        _ => (404, None),
    })
}

/// Tells the session's chat which conversation the agent's terminal app shows, from a program of
/// the terminal: `conversation` empty when it shows none yet.
pub(crate) async fn report_shown(session: &str, conversation: &str) {
    const REPORT_TIME: Duration = Duration::from_secs(1);
    let Some(socket) = std::env::var_os(super::LINK_VARIABLE) else {
        return;
    };
    let body = json!({
        "v": claude::VERSION,
        "terminal": session,
        "link": "title",
        "conversation": conversation,
    })
    .to_string();
    let request = format!(
        "POST /v1/conversation HTTP/1.1\r\nhost: kodosi\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    let sent = async {
        let mut stream = kodosi_os::ipc::connect_file(Path::new(&socket)).await?;
        stream.write_all(request.as_bytes()).await?;
        stream.flush().await?;
        // The answer comes once the chat holds the conversation.
        stream.read(&mut [0; 64]).await
    };
    drop(tokio::time::timeout(REPORT_TIME, sent).await);
}

#[cfg(unix)]
fn process_session_of(pid: u32) -> Option<u32> {
    kodosi_pty::process_session(pid)
}

#[cfg(not(unix))]
const fn process_session_of(_pid: u32) -> Option<u32> {
    None
}

/// Attaches the peer process's launch arguments to its `hello` event. Some session settings,
/// such as Claude Code's permission flags, appear only on the command line and nowhere else.
fn started_with(events: &mut [Value], peer: Option<u32>) {
    let Some(hello) = events
        .iter_mut()
        .find(|event| event.get("k").and_then(Value::as_str) == Some("hello"))
    else {
        return;
    };
    if let Some(start) = peer.and_then(kodosi_pty::process_start) {
        hello["arguments"] = json!(start.arguments);
    }
}

/// Waits up to `HOLD` for `answer` while monitoring `stream` for peer disconnect.
/// Returns `Some(Some(val))` on reply, `Some(None)` on timeout or dropped channel,
/// and `None` if the peer closed the connection or exceeded `MOST_KEPT`.
async fn wait<T>(
    stream: &mut kodosi_os::ipc::Stream,
    kept: &mut Vec<u8>,
    mut answer: oneshot::Receiver<T>,
) -> Option<Option<T>> {
    let hold = tokio::time::sleep(HOLD);
    tokio::pin!(hold);
    loop {
        tokio::select! {
            answer = &mut answer => return Some(answer.ok()),
            () = &mut hold => return Some(None),
            read = stream.read_buf(kept) => match read {
                Ok(more) if more > 0 && kept.len() <= MOST_KEPT => {}
                _ => return None,
            },
        }
    }
}
