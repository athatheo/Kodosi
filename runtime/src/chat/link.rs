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
const HOLD: Duration = Duration::from_secs(20);
const MOST_CONNECTIONS: usize = 256;
pub(super) const MOST_EVENTS: usize = 4096;
const MOST_NAME: usize = 64;
const MOST_KEPT: usize = 9 * 1024 * 1024;

type Rooms = Arc<Mutex<HashMap<Uuid, mpsc::WeakSender<Job>>>>;
type Variables = Vec<(&'static str, String)>;

pub(crate) struct SessionChat {
    pub(crate) handle: ChatHandle,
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
    pictures: Option<Arc<Path>>,
    addresses: Arc<[(&'static str, String)]>,
    codex: Option<CodexAddresses>,
    stop: CancellationToken,
    _served: Arc<tokio_util::sync::DropGuard>,
}

#[derive(Clone)]
struct CodexAddresses {
    namespace: Arc<str>,
    #[cfg(target_os = "macos")]
    packages: Arc<super::codex_link::Packages>,
    stop: CancellationToken,
    tasks: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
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
            Ok((addresses, namespace)) => {
                (addresses, CodexAddresses::new(namespace, &stop, root).await)
            }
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
            stop: stop.clone(),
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
            stop: stop.clone(),
            _served: Arc::new(stop.drop_guard()),
        }
    }

    pub(crate) async fn shutdown(&self) {
        self.stop.cancel();
        let Some(codex) = &self.codex else {
            return;
        };
        codex.shutdown().await;
    }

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

    pub(crate) fn reach(&self, peers: Vec<Peer>) {
        self.peers.send_if_modified(|known| {
            let changed = **known != peers;
            if changed {
                *known = Arc::new(peers);
            }
            changed
        });
    }

    pub(crate) fn codex_servers(&self) -> Option<String> {
        let folder = kodosi_os::ipc::private_dir(&self.codex.as_ref()?.namespace).ok()?;
        super::codex_link::address(&folder.join(super::codex_link::NAME))
    }
}

impl CodexAddresses {
    async fn new(namespace: Arc<str>, stop: &CancellationToken, _root: &Path) -> Option<Self> {
        Self::endpoints(&namespace, Uuid::max())?;
        Some(Self {
            namespace,
            #[cfg(target_os = "macos")]
            packages: super::codex_link::Packages::open(_root).await,
            stop: stop.clone(),
            tasks: Arc::new(Mutex::new(Vec::new())),
        })
    }

    fn serve(&self, session: Uuid, chat: &ChatHandle, pictures: Option<PathBuf>) -> Option<String> {
        let (endpoint, server) = Self::endpoints(&self.namespace, session)?;
        let address = super::codex_link::address(endpoint.address())?;
        let task = tokio::spawn(super::codex_link::serve(
            endpoint,
            super::codex_link::ServerAddress {
                socket: server.address().to_owned(),
                #[cfg(target_os = "macos")]
                packages: Arc::clone(&self.packages),
            },
            chat.jobs(),
            chat.linked(),
            self.stop.clone(),
            pictures,
        ));
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        tasks.retain(|handle| !handle.is_finished());
        tasks.push(task);
        Some(address)
    }

    async fn shutdown(&self) {
        let tasks = {
            let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *tasks)
        };
        drop(
            tokio::time::timeout(Duration::from_secs(3), async {
                for task in tasks {
                    drop(task.await);
                }
            })
            .await,
        );
    }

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
    #[cfg(unix)]
    if let Ok(folder) = kodosi_os::ipc::private_dir(&namespace) {
        super::codex_link::end_left_servers(&folder).await;
    }
    Ok((addresses, namespace.into()))
}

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
            if events.len() > MOST_EVENTS {
                return Some((413, None));
            }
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
            let process_session = peer.and_then(process_session_of);
            let shows = Job::AppShows {
                conversation: name("conversation"),
                process_session,
            };
            let plan = Job::AppPlan {
                plan: body.get("status").and_then(|status| {
                    crate::agents::antigravity_status(status, crate::identity::now_ms())
                }),
                process_session,
            };
            if room.send(shows).await.is_ok() && room.send(plan).await.is_ok() {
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

pub(crate) async fn report_shown(session: &str, conversation: &str, status: &Value) {
    const REPORT_TIME: Duration = Duration::from_secs(1);
    let Some(socket) = std::env::var_os(super::LINK_VARIABLE) else {
        return;
    };
    let body = json!({
        "v": claude::VERSION,
        "terminal": session,
        "link": "title",
        "conversation": conversation,
        "status": status,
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

async fn wait<T>(
    stream: &mut kodosi_os::ipc::Stream,
    kept: &mut Vec<u8>,
    mut answer: oneshot::Receiver<T>,
) -> Option<Option<T>> {
    let hold = tokio::time::sleep(HOLD);
    tokio::pin!(hold);
    loop {
        tokio::select! {
            biased;
            answer = &mut answer => return Some(answer.ok()),
            () = &mut hold => return Some(answer.try_recv().ok()),
            read = stream.read_buf(kept) => match read {
                Ok(more) if more > 0 && kept.len() <= MOST_KEPT => {}
                _ => return None,
            },
        }
    }
}
