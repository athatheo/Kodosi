use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    pin::Pin,
    process::Stdio,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

#[cfg(target_os = "macos")]
use std::sync::Weak;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    agent::ask_name,
    codex::Codex,
    pictures::Cache,
    room::{Asked, Job},
};

/// The app-server records its first client as its primary user agent, so Codex connects first.
const AFTER_CODEX: Duration = Duration::from_millis(600);
/// Codex waits 10 seconds for its server.
const START: Duration = Duration::from_secs(10);
/// The rest of that time lets the installed program start when a new copy takes longer.
#[cfg(target_os = "macos")]
const CHECK: Duration = Duration::from_secs(5);
/// The first run of a new copy took 14 seconds when a restarted Mac opened 32 terminals.
#[cfg(target_os = "macos")]
const LONGEST_CHECK: Duration = Duration::from_secs(60);
const START_STEP: Duration = Duration::from_millis(10);
const END: Duration = Duration::from_secs(2);
const ANSWER: Duration = Duration::from_secs(15);
const ASK_AGAIN: Duration = Duration::from_secs(20);
const MOST_WAITING: usize = 64;

pub(super) const NAME: &str = "codex-";

pub(super) fn address(socket: &Path) -> Option<String> {
    socket.to_str().map(|path| format!("unix://{path}"))
}

#[cfg(unix)]
pub(super) async fn end_left_servers(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for socket in entries.flatten().map(|entry| entry.path()) {
        let left = socket.extension().is_some_and(|kind| kind == "sock")
            && socket
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(NAME));
        if !left {
            continue;
        }
        if let Ok(stream) = kodosi_os::ipc::connect_file(&socket).await
            && let Some(server) = stream.peer_pid()
        {
            drop(stream);
            tracing::info!(server, "a server of Codex that an earlier host left ends");
            end_left(server, &socket).await;
        }
        drop(std::fs::remove_file(&socket));
    }
}

#[cfg(unix)]
async fn end_left(server: u32, socket: &Path) {
    kodosi_os::process::end_group(server, false);
    let ended = async {
        while kodosi_os::ipc::connect_file(socket).await.is_ok() {
            tokio::time::sleep(START_STEP).await;
        }
    };
    if tokio::time::timeout(END, ended).await.is_err() {
        kodosi_os::process::end_group(server, true);
    }
}

pub(super) struct ServerAddress {
    pub(super) socket: PathBuf,
    #[cfg(target_os = "macos")]
    pub(super) packages: Arc<Packages>,
}

pub(super) async fn serve(
    endpoint: kodosi_os::ipc::Endpoint,
    server: ServerAddress,
    room: mpsc::WeakSender<Job>,
    mut chat: watch::Receiver<Option<crate::terminal::ChatAgent>>,
    stop: CancellationToken,
    pictures: Option<Arc<Cache>>,
) {
    let mut listener = match kodosi_os::ipc::Listener::bind(&endpoint).await {
        Ok(listener) => listener,
        Err(error) => {
            tracing::warn!(%error, "a session has no address for Codex's server");
            return;
        }
    };
    loop {
        let first = tokio::select! {
            () = stop.cancelled() => return,
            gone = chat.wait_for(|_| false) => {
                drop(gone);
                return;
            }
            accepted = listener.accept() => match accepted {
                Ok(stream) => stream,
                Err(_) => return,
            },
        };
        let Some(room) = room.upgrade() else {
            return;
        };
        session(first, &mut listener, &server, room, pictures.clone(), &stop).await;
    }
}

async fn session(
    first: kodosi_os::ipc::Stream,
    listener: &mut kodosi_os::ipc::Listener,
    address: &ServerAddress,
    room: mpsc::Sender<Job>,
    pictures: Option<Arc<Cache>>,
    stop: &CancellationToken,
) {
    let Some(start) = first.peer_pid().and_then(kodosi_pty::process_start) else {
        return;
    };
    let server = tokio::select! {
        () = stop.cancelled() => return,
        started = Server::start(&start, address) => match started {
            Ok(server) => server,
            Err(error) => {
                tracing::warn!(%error, "Codex's server did not start for a session");
                return;
            }
        }
    };
    let socket = &address.socket;
    let mut relays = JoinSet::new();
    let (codex_ready, ready) = oneshot::channel();
    relays.spawn(relay(first, socket.to_owned(), Some(codex_ready)));
    let left = stop.child_token();
    let mut ours = JoinSet::new();
    ours.spawn(follow(
        socket.to_owned(),
        room,
        left.clone(),
        pictures,
        ready,
    ));
    let mut listens = true;
    while !relays.is_empty() {
        tokio::select! {
            () = stop.cancelled() => break,
            accepted = listener.accept(), if listens => match accepted {
                Ok(stream) => {
                    relays.spawn(relay(stream, socket.to_owned(), None));
                }
                Err(_) => listens = false,
            },
            _ = relays.join_next() => {}
        }
    }
    relays.abort_all();
    left.cancel();
    drop(tokio::time::timeout(END, ours.join_next()).await);
    ours.abort_all();
    server.stop().await;
}

async fn relay(
    mut codex: kodosi_os::ipc::Stream,
    socket: PathBuf,
    ready: Option<oneshot::Sender<()>>,
) {
    let Ok(server) = kodosi_os::ipc::connect_file(&socket).await else {
        return;
    };
    let mut server = Answered {
        inner: server,
        ready,
        matched: 0,
    };
    drop(tokio::io::copy_bidirectional(&mut codex, &mut server).await);
}

struct Answered<S> {
    inner: S,
    ready: Option<oneshot::Sender<()>>,
    matched: u8,
}

impl<S: AsyncRead + Unpin> AsyncRead for Answered<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let poll = Pin::new(&mut this.inner).poll_read(cx, buf);
        if matches!(poll, Poll::Ready(Ok(()))) && this.ready.is_some() {
            for &byte in &buf.filled()[before..] {
                if this.matched == 4 {
                    if let Some(signal) = this.ready.take() {
                        let _ = signal.send(());
                    }
                    break;
                }
                this.matched = match (this.matched, byte) {
                    (0 | 2, b'\r') | (1 | 3, b'\n') => this.matched + 1,
                    (_, b'\r') => 1,
                    _ => 0,
                };
            }
        }
        poll
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Answered<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

struct Server {
    child: tokio::process::Child,
    group: kodosi_os::process::Group,
    socket: PathBuf,
    #[cfg(target_os = "macos")]
    _package: Option<Arc<Package>>,
}

#[cfg(target_os = "macos")]
struct Package {
    folder: PathBuf,
}

#[cfg(target_os = "macos")]
impl Package {
    fn program(&self) -> PathBuf {
        self.folder.join("package/bin/codex")
    }

    fn installed(&self) -> PathBuf {
        self.folder.join("installed")
    }

    /// The name also changes when the installed program is overwritten in place.
    fn name_for(installed: &Path) -> std::io::Result<String> {
        use std::os::unix::fs::MetadataExt as _;

        let file = installed.metadata()?;
        Ok(format!(
            "{}-{}-{}",
            file.ino(),
            file.mtime(),
            file.mtime_nsec()
        ))
    }

    /// Any failure counts, because a new copy costs only one slow start.
    async fn runs(&self) -> bool {
        let program = self.program();
        if !program.with_file_name("codex-code-mode-host").is_file() {
            return false;
        }
        let mut version = tokio::process::Command::new(program);
        version
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        kodosi_os::process::without_terminal(version.as_std_mut());
        tokio::time::timeout(LONGEST_CHECK, version.status())
            .await
            .is_ok_and(|ended| ended.is_ok_and(|status| status.success()))
    }
}

/// macOS holds the first run of a new file until it has checked it, for longer than Codex waits
/// when the computer is busy. A copy therefore stays while its link leads to the same program.
#[cfg(target_os = "macos")]
impl Drop for Package {
    fn drop(&mut self) {
        let name = Self::name_for(&self.installed());
        if !name.is_ok_and(|name| self.folder.ends_with(name)) {
            drop(std::fs::remove_dir_all(&self.folder));
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) struct Packages {
    folder: PathBuf,
    used: Arc<tokio::sync::Mutex<Vec<Weak<Package>>>>,
}

#[cfg(target_os = "macos")]
impl Packages {
    pub(super) async fn open(root: &Path) -> Arc<Self> {
        let folder = root.join("codex-packages");
        let packages = folder.clone();
        drop(tokio::task::spawn_blocking(move || Self::remove_others(&packages, &[])).await);
        Arc::new(Self {
            folder,
            used: Arc::default(),
        })
    }

    async fn for_server(self: &Arc<Self>, program: &Path) -> Option<Arc<Package>> {
        let source = program.parent()?.parent()?;
        if !program.ends_with("bin/codex") || !source.parent()?.ends_with("Caskroom/codex") {
            return None;
        }
        let source = source.to_owned();
        let packages = Arc::clone(self);
        let kept = async {
            let used = Arc::clone(&self.used).lock_owned().await;
            tokio::spawn(async move { packages.keep(source, used).await }).await?
        };
        tokio::time::timeout(CHECK, kept)
            .await
            .unwrap_or_else(|late| Err(late.into()))
            .inspect_err(
                |error| tracing::warn!(%error, "could not keep Codex's package for this session"),
            )
            .ok()
    }

    /// This runs in its own task because a new copy stays unchecked when its first run ends early.
    async fn keep(
        &self,
        source: PathBuf,
        mut used: tokio::sync::OwnedMutexGuard<Vec<Weak<Package>>>,
    ) -> std::io::Result<Arc<Package>> {
        used.retain(|package| package.strong_count() > 0);
        let folder = self
            .folder
            .join(Package::name_for(&source.join("bin/codex"))?);
        let current: Vec<_> = used.iter().filter_map(Weak::upgrade).collect();
        if let Some(package) = current.iter().find(|package| package.folder == folder) {
            return Ok(Arc::clone(package));
        }
        let packages = self.folder.clone();
        let package = tokio::task::spawn_blocking(move || {
            if !folder.exists() {
                Self::remove_others(&packages, &current);
                Self::copy(&source, &packages, &folder)?;
            }
            std::io::Result::Ok(Package { folder })
        })
        .await??;
        if !package.runs().await {
            std::fs::remove_file(package.installed())?;
            return Err(std::io::Error::other(
                "the copy of Codex is not complete or does not run",
            ));
        }
        let package = Arc::new(package);
        used.push(Arc::downgrade(&package));
        Ok(package)
    }

    fn copy(source: &Path, packages: &Path, folder: &Path) -> std::io::Result<()> {
        const MOST_ENTRIES: usize = 128;

        kodosi_os::fs::create_private_dir(packages)?;
        let stage = tempfile::tempdir_in(packages)?;
        let package = stage.path().join("package");
        std::fs::create_dir(&package)?;
        kodosi_os::fs::clone_dir(source, &package, MOST_ENTRIES)?;
        std::os::unix::fs::symlink(source.join("bin/codex"), stage.path().join("installed"))?;
        std::fs::rename(stage.path(), folder)
    }

    fn remove_others(packages: &Path, used: &[Arc<Package>]) {
        for entry in std::fs::read_dir(packages).into_iter().flatten().flatten() {
            let folder = entry.path();
            if !used.iter().any(|package| package.folder == folder) {
                drop(Package { folder });
            }
        }
    }
}

impl Server {
    fn spawn(
        start: &kodosi_pty::ProcessStart,
        socket: &Path,
        program: &Path,
    ) -> std::io::Result<tokio::process::Child> {
        let mut command = tokio::process::Command::new(program);
        command
            .arg("app-server")
            .arg("--listen")
            .arg(address(socket).unwrap_or_default())
            .args(settings(&start.arguments))
            .arg("-c")
            .arg(crate::agents::codex_instructions(
                crate::agents::CONTEXT.trim(),
            ))
            .args(["-c", "tools.update_plan.enabled=true"])
            .env_clear()
            .envs(start.variables.iter().map(|(name, value)| (name, value)))
            .current_dir(&start.directory)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        kodosi_os::process::without_terminal(command.as_std_mut());
        command.spawn()
    }

    async fn start(
        start: &kodosi_pty::ProcessStart,
        address: &ServerAddress,
    ) -> std::io::Result<Self> {
        let begun = tokio::time::Instant::now();
        let socket = &address.socket;
        if socket.symlink_metadata().is_ok() {
            std::fs::remove_file(socket)?;
        }
        let spawn = |program: &Path| Self::spawn(start, socket, program);
        #[cfg(target_os = "macos")]
        let (child, package) = if let Some(package) =
            address.packages.for_server(&start.program).await
            && let Ok(child) = spawn(&package.program()).inspect_err(
                |error| tracing::warn!(%error, "starting Codex from the installed package"),
            ) {
            (child, Some(package))
        } else {
            (spawn(&start.program)?, None)
        };
        #[cfg(not(target_os = "macos"))]
        let child = spawn(&start.program)?;
        let pid = child
            .id()
            .ok_or_else(|| std::io::Error::other("the server ended as it started"))?;
        let group = kodosi_os::process::Group::of(pid)?;
        let mut server = Self {
            child,
            group,
            socket: socket.to_owned(),
            #[cfg(target_os = "macos")]
            _package: package,
        };
        loop {
            if kodosi_os::ipc::connect_file(socket).await.is_ok() {
                return Ok(server);
            }
            if server.child.try_wait()?.is_some() || begun.elapsed() > START {
                return Err(std::io::Error::other("the server does not take programs"));
            }
            tokio::time::sleep(START_STEP).await;
        }
    }

    async fn stop(mut self) {
        if self.child.id().is_some() {
            self.group.end(false);
            drop(tokio::time::timeout(END, self.child.wait()).await);
        }
        self.group.end(true);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.group.end(true);
        drop(std::fs::remove_file(&self.socket));
    }
}

fn settings(arguments: &[String]) -> Vec<&str> {
    let mut settings = Vec::new();
    let mut rest = arguments
        .iter()
        .skip(1)
        .map(String::as_str)
        .take_while(|arg| *arg != "--");
    while let Some(argument) = rest.next() {
        match argument {
            "-c" | "--config" | "--enable" | "--disable" => {
                if let Some(value) = rest.next() {
                    settings.extend([argument, value]);
                }
            }
            _ if ["-c=", "--config=", "--enable=", "--disable="]
                .iter()
                .any(|flag| argument.starts_with(flag)) =>
            {
                settings.push(argument);
            }
            _ => {}
        }
    }
    settings
}

async fn follow(
    socket: PathBuf,
    room: mpsc::Sender<Job>,
    left: CancellationToken,
    pictures: Option<Arc<Cache>>,
    ready: oneshot::Receiver<()>,
) {
    tokio::select! {
        biased;
        () = left.cancelled() => return,
        Ok(()) = ready => {}
        () = tokio::time::sleep(AFTER_CODEX) => {}
    }
    let Ok(stream) = kodosi_os::ipc::connect_file(&socket).await else {
        return;
    };
    report(stream, room, left, pictures).await;
}

struct Reports {
    room: mpsc::Sender<Job>,
    link: String,
    batch: u64,
    pictures: Option<Arc<Cache>>,
}

impl Reports {
    async fn tell(&mut self, mut event: Value) -> bool {
        if let Some(folder) = &self.pictures
            && super::codex::has_pictures(&event)
        {
            let folder = folder.clone();
            event = tokio::task::spawn_blocking(move || {
                super::codex::take_pictures(&mut event, &folder.0);
                event
            })
            .await
            .unwrap_or_default();
        }
        event["t"] = crate::identity::now_ms().into();
        self.batch += 1;
        let (reply, heard) = oneshot::channel();
        let job = Job::Events {
            link: self.link.clone(),
            batch: self.batch,
            events: vec![event],
            process_session: None,
            reply,
        };
        self.room.send(job).await.is_ok() && heard.await == Ok(true)
    }
}

pub(super) async fn report<S>(
    stream: S,
    room: mpsc::Sender<Job>,
    left: CancellationToken,
    pictures: Option<Arc<Cache>>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Some((mut server, mut reports)) = greet(stream, room.clone()).await else {
        return;
    };
    reports.pictures = pictures;
    let (commands, mut asked) = mpsc::channel::<Value>(MOST_WAITING);
    let (decisions, mut decided) = mpsc::channel::<(Value, Value)>(MOST_WAITING);
    let asking = tokio::spawn(ask_for_commands(
        room.clone(),
        reports.link.clone(),
        commands,
    ));
    let mut calls = Calls::default();
    loop {
        tokio::select! {
            () = left.cancelled() => break,
            message = server.next() => {
                let Some(Ok(message)) = message else {
                    break;
                };
                let Some((event, request)) = calls.heard(&message) else {
                    continue;
                };
                if !reports.tell(event).await {
                    break;
                }
                if let Some(id) = request {
                    tokio::spawn(wait_for_decision(
                        room.clone(),
                        reports.link.clone(),
                        id,
                        decisions.clone(),
                    ));
                }
            }
            command = asked.recv() => {
                let Some(command) = command else {
                    break;
                };
                if say(&mut server, &calls.make(command)).await.is_err() {
                    break;
                }
            }
            Some((id, decision)) = decided.recv() => {
                if say(&mut server, &json!({"id": id, "result": decision})).await.is_err() {
                    break;
                }
            }
        }
    }
    asking.abort();
    reports.tell(json!({"k": "end"})).await;
}

async fn greet<S>(stream: S, room: mpsc::Sender<Job>) -> Option<(WebSocketStream<S>, Reports)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (mut server, _) = tokio_tungstenite::client_async("ws://localhost/", stream)
        .await
        .ok()?;
    let hello = json!({
        "method": "initialize",
        "id": 0,
        "params": {
            "clientInfo": {"name": "kodosi", "title": "Kodosi", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {
                "experimentalApi": true,
                "optOutNotificationMethods": [
                    "item/reasoning/textDelta",
                    "rawResponseItem/completed",
                    "rawResponse/completed",
                    "item/commandExecution/terminalInteraction",
                    "turn/diff/updated",
                ],
            },
        },
    });
    say(&mut server, &hello).await.ok()?;
    answer_to(&mut server, 0).await?;
    say(&mut server, &json!({"method": "initialized"}))
        .await
        .ok()?;
    let mut reports = Reports {
        room,
        link: Uuid::now_v7().to_string(),
        batch: 0,
        pictures: None,
    };
    let greeting = json!({"k": "hello", "agent": Codex::NAME});
    reports.tell(greeting).await.then_some((server, reports))
}

#[derive(Default)]
struct Calls {
    made: u64,
    tags: HashMap<u64, String>,
}

impl Calls {
    fn make(&mut self, mut command: Value) -> Value {
        self.made += 1;
        self.tags.insert(
            self.made,
            command["tag"].as_str().unwrap_or_default().to_owned(),
        );
        let mut call = json!({"method": command["m"], "id": self.made});
        if !command["p"].is_null() {
            call["params"] = command["p"].take();
        }
        call
    }

    fn heard(&mut self, message: &Message) -> Option<(Value, Option<Value>)> {
        let Message::Text(text) = message else {
            return None;
        };
        let Value::Object(mut message) = serde_json::from_str(text.as_str()).ok()? else {
            return None;
        };
        let id = message.remove("id");
        if let Some(method) = message.remove("method") {
            let mut event = json!({"k": "note"});
            if let Some(id) = &id {
                event["k"] = "request".into();
                event["id"] = id.clone();
            }
            event["m"] = method;
            event["p"] = message.remove("params").unwrap_or_default();
            return Some((event, id));
        }
        let tag = self.tags.remove(&id?.as_u64()?)?;
        let mut answer = json!({"k": "reply", "tag": tag});
        answer["r"] = message.remove("result").unwrap_or_default();
        answer["e"] = message.remove("error").unwrap_or_default();
        Some((answer, None))
    }
}

async fn say<S>(server: &mut WebSocketStream<S>, message: &Value) -> Result<(), ()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    server
        .send(Message::text(message.to_string()))
        .await
        .map_err(|_| ())
}

async fn answer_to<S>(server: &mut WebSocketStream<S>, id: u64) -> Option<Value>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let answer = async {
        while let Some(Ok(message)) = server.next().await {
            if let Message::Text(text) = message
                && let Ok(message) = serde_json::from_str::<Value>(text.as_str())
                && message.get("method").is_none()
                && message.get("id").and_then(Value::as_u64) == Some(id)
            {
                return Some(message);
            }
        }
        None
    };
    tokio::time::timeout(ANSWER, answer).await.ok().flatten()
}

async fn ask_for_commands(room: mpsc::Sender<Job>, link: String, commands: mpsc::Sender<Value>) {
    loop {
        let (reply, mut next) = oneshot::channel();
        let job = Job::Next {
            link: link.clone(),
            reply,
        };
        if room.send(job).await.is_err() {
            return;
        }
        let wait = tokio::time::sleep(ASK_AGAIN);
        tokio::pin!(wait);
        let received = tokio::select! {
            biased;
            res = &mut next => res.ok(),
            () = &mut wait => next.try_recv().ok(),
        };
        match received {
            Some(Some(given)) => {
                for command in given {
                    if commands.send(command).await.is_err() {
                        return;
                    }
                }
            }
            Some(None) => return,
            None => {}
        }
    }
}

async fn wait_for_decision(
    room: mpsc::Sender<Job>,
    link: String,
    id: Value,
    decisions: mpsc::Sender<(Value, Value)>,
) {
    let Some(ask) = ask_name(&id) else {
        return;
    };
    let (reply, asked) = oneshot::channel();
    if room.send(Job::Ask { link, ask, reply }).await.is_err() {
        return;
    }
    if let Ok(Asked::Decision(decision)) = asked.await {
        drop(decisions.send((id, decision)).await);
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    mod packages {
        use std::{
            fs,
            os::unix::fs::MetadataExt as _,
            path::{Path, PathBuf},
            sync::Arc,
        };

        use kodosi_os::process::write_program;

        use super::super::{LONGEST_CHECK, Package, Packages};

        const PROGRAM: &str = "#!/bin/sh\nexit 0\n";
        const HELD: &str = r#"#!/bin/sh
until [ -e "$0.checked" ]; do sleep 0.01; done
echo "$1" >> "$0.runs"
"#;
        const TOOL: &str = "codex-code-mode-host";

        fn root(temp: &tempfile::TempDir) -> PathBuf {
            kodosi_os::fs::canonicalize(temp.path()).unwrap()
        }

        fn install(root: &Path, version: &str) -> PathBuf {
            let bin = root.join("Caskroom/codex").join(version).join("bin");
            fs::create_dir_all(&bin).unwrap();
            write_program(&bin.join("codex"), PROGRAM).unwrap();
            fs::write(bin.join(TOOL), version).unwrap();
            bin.join("codex")
        }

        fn copy_of(program: &Path, packages: &Packages) -> PathBuf {
            let name = Package::name_for(program).unwrap();
            packages.folder.join(name).join("package/bin/codex")
        }

        async fn keep(packages: &Packages, program: &Path) -> std::io::Result<Arc<Package>> {
            let source = program.ancestors().nth(2).unwrap().to_owned();
            let used = Arc::clone(&packages.used).lock_owned().await;
            packages.keep(source, used).await
        }

        fn uninstall(root: &Path, version: &str) {
            fs::remove_dir_all(root.join("Caskroom/codex").join(version)).unwrap();
        }

        #[tokio::test]
        async fn codex_tools_survive_upgrade_until_the_last_server_stops() {
            let temp = tempfile::tempdir().unwrap();
            let root = root(&temp);
            let packages = Packages::open(&root).await;
            let old = install(&root, "first");
            let first = keep(&packages, &old).await.unwrap();
            let second = keep(&packages, &old).await.unwrap();
            assert_eq!(first.program(), second.program());
            let kept = first.program().with_file_name(TOOL);
            drop(first);

            let new = install(&root, "second");
            uninstall(&root, "first");
            let next = keep(&packages, &new).await.unwrap();
            assert_eq!(fs::read_to_string(&kept).unwrap(), "first");
            assert_eq!(
                fs::read_to_string(next.program().with_file_name(TOOL)).unwrap(),
                "second"
            );
            drop(second);
            assert!(!kept.exists());
        }

        #[tokio::test]
        async fn the_next_host_runs_the_copy_of_codex_that_macos_has_checked() {
            let temp = tempfile::tempdir().unwrap();
            let root = root(&temp);
            let old = install(&root, "first");
            let packages = Packages::open(&root).await;
            let checked = keep(&packages, &old).await.unwrap().program();
            let file = fs::metadata(&checked).unwrap().ino();
            drop(packages);

            let packages = Packages::open(&root).await;
            let package = keep(&packages, &old).await.unwrap();
            assert_eq!(package.program(), checked);
            assert_eq!(fs::metadata(&checked).unwrap().ino(), file);
            drop(package);

            let new = install(&root, "second");
            uninstall(&root, "first");
            let upgraded = keep(&packages, &new).await.unwrap().program();
            assert!(!checked.exists());
            drop(packages);

            uninstall(&root, "second");
            drop(Packages::open(&root).await);
            assert!(!upgraded.exists());
        }

        #[tokio::test]
        async fn a_copy_of_codex_that_does_not_run_is_replaced() {
            let temp = tempfile::tempdir().unwrap();
            let root = root(&temp);
            let program = install(&root, "first");
            let packages = Packages::open(&root).await;
            let copy = keep(&packages, &program).await.unwrap().program();

            for damage in [
                |copy: &Path| write_program(copy, "#!/bin/sh\nexit 1\n").unwrap(),
                |copy: &Path| fs::remove_file(copy).unwrap(),
                |copy: &Path| fs::remove_file(copy.with_file_name(TOOL)).unwrap(),
            ] {
                damage(&copy);
                assert!(keep(&packages, &program).await.is_err());
                assert_eq!(keep(&packages, &program).await.unwrap().program(), copy);
            }
        }

        #[tokio::test]
        async fn a_program_written_over_codex_gets_a_new_copy() {
            let temp = tempfile::tempdir().unwrap();
            let root = root(&temp);
            let program = install(&root, "first");
            let packages = Packages::open(&root).await;
            let old = keep(&packages, &program).await.unwrap().program();
            write_program(&program, PROGRAM).unwrap();
            let new = keep(&packages, &program).await.unwrap().program();
            assert_ne!(new, old);
            assert!(!old.exists());
        }

        #[tokio::test(start_paused = true)]
        async fn sessions_of_codex_start_while_macos_checks_a_new_copy() {
            let temp = tempfile::tempdir().unwrap();
            let root = root(&temp);
            let program = install(&root, "first");
            write_program(&program, HELD).unwrap();
            let packages = Packages::open(&root).await;
            assert!(packages.for_server(&program).await.is_none());
            assert!(packages.for_server(&program).await.is_none());

            tokio::time::resume();
            let copy = copy_of(&program, &packages);
            fs::write(copy.with_extension("checked"), "").unwrap();
            drop(packages.used.lock().await);
            let runs = fs::read_to_string(copy.with_extension("runs")).unwrap();
            assert_eq!(runs, "--version\n");
        }

        #[tokio::test(start_paused = true)]
        async fn a_copy_that_macos_does_not_finish_checking_is_removed() {
            let temp = tempfile::tempdir().unwrap();
            let root = root(&temp);
            let program = install(&root, "first");
            write_program(&program, HELD).unwrap();
            let packages = Packages::open(&root).await;
            assert!(packages.for_server(&program).await.is_none());
            let copy = copy_of(&program, &packages);
            assert!(copy.exists());
            let ended = tokio::time::timeout(LONGEST_CHECK * 2, packages.used.lock()).await;
            drop(ended.unwrap());
            assert!(!copy.exists());
        }
    }

    #[test]
    fn codex_keeps_prompt_text_out_of_server_settings() {
        let arguments = [
            "codex",
            "--enable",
            "feature",
            "-c",
            "key=value",
            "--",
            "--config=prompt",
        ]
        .map(str::to_owned);
        assert_eq!(
            super::settings(&arguments),
            ["--enable", "feature", "-c", "key=value"]
        );
    }
}
