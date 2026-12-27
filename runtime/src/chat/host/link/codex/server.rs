//! The server of Codex that runs for one session.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[cfg(target_os = "macos")]
use std::sync::Arc;

#[cfg(unix)]
use super::NAME;
use super::{END, address};
use crate::agents::server::Lines;

/// Codex gives up on its server after this long.
#[cfg(target_os = "macos")]
const CODEX_WAIT: Duration = Duration::from_secs(10);
const START_STEP: Duration = Duration::from_millis(10);
/// A server can have much to do before it takes programs: it fetches the settings of a company, and
/// reads in every conversation after an update. One that is stopped there blocks all others of its
/// account for a quarter of an hour, so it goes on when its Codex has left.
const START_LIMIT: Duration = Duration::from_mins(5);
const MOST_COMPLAINT: usize = 4 * 1024;

#[cfg(unix)]
pub(in super::super) async fn end_left_servers(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    // One that takes its time does not hold up the others, nor the start of this host for long.
    let mut ending = tokio::task::JoinSet::new();
    for socket in entries.flatten().map(|entry| entry.path()) {
        let left = socket.extension().is_some_and(|kind| kind == "sock")
            && socket
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(NAME));
        if !left {
            continue;
        }
        ending.spawn(async move {
            if let Ok(stream) = kodosi_os::ipc::connect_file(&socket).await
                && let Some(server) = kodosi_os::ipc::peer_pid(&stream)
            {
                drop(stream);
                tracing::info!(server, "a server of Codex that an earlier host left ends");
                end_left(server, &socket).await;
            }
            drop(std::fs::remove_file(&socket));
        });
    }
    ending.join_all().await;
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

pub(in super::super) struct ServerAddress {
    pub(in super::super) socket: PathBuf,
    #[cfg(target_os = "macos")]
    pub(in super::super) packages: Arc<Packages>,
}

pub(super) struct Server {
    child: tokio::process::Child,
    group: kodosi_os::process::Group,
    socket: PathBuf,
}

#[cfg(target_os = "macos")]
pub(in super::super) struct Packages {
    folder: PathBuf,
    copying: Arc<tokio::sync::Mutex<()>>,
}

#[cfg(target_os = "macos")]
impl Packages {
    fn version(program: &Path) -> std::io::Result<String> {
        use std::os::unix::fs::MetadataExt as _;
        let f = program.metadata()?;
        Ok(format!("{}-{}-{}", f.ino(), f.mtime(), f.mtime_nsec()))
    }

    // Only prune at host start. An older server may still need its tools after an upgrade.
    pub(in super::super) async fn open(root: &Path) -> Arc<Self> {
        let folder = root.join("codex-packages");
        if let Ok(mut entries) = tokio::fs::read_dir(&folder).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                let path = entry.path();
                if !Self::version(&path.join("installed")).is_ok_and(|name| path.ends_with(name)) {
                    drop(tokio::fs::remove_dir_all(path).await);
                }
            }
        }
        Arc::new(Self {
            folder,
            copying: Arc::default(),
        })
    }

    async fn for_server(&self, program: &Path) -> Option<PathBuf> {
        let source = program.parent()?.parent()?;
        if !program.ends_with("bin/codex") || !source.parent()?.ends_with("Caskroom/codex") {
            return None;
        }
        let folder = self.folder.join(Self::version(program).ok()?);
        let copy = folder.join("package/bin/codex");
        // Codex waits ten seconds. Give the installed program the second half
        // while macOS finishes checking the first copy for future sessions.
        let ready = async {
            let guard = Arc::clone(&self.copying).lock_owned().await;
            if copy.is_file() && copy.with_file_name("codex-code-mode-host").is_file() {
                return Ok(());
            }
            let source = source.to_owned();
            let root = self.folder.clone();
            tokio::spawn(async move {
                let _guard = guard;
                Self::prepare(source, root, folder).await
            })
            .await?
        };
        tokio::time::timeout(CODEX_WAIT / 2, ready)
            .await
            .ok()?
            .inspect_err(|error| tracing::warn!(%error, "could not keep Codex's package"))
            .ok()
            .map(|()| copy)
    }

    async fn prepare(source: PathBuf, root: PathBuf, folder: PathBuf) -> std::io::Result<()> {
        drop(tokio::fs::remove_dir_all(&folder).await);
        let stage = tokio::task::spawn_blocking(move || {
            kodosi_os::fs::create_private_dir(&root)?;
            let stage = tempfile::tempdir_in(root)?;
            let package = stage.path().join("package");
            std::fs::create_dir(&package)?;
            kodosi_os::fs::clone_dir(&source, &package, 128)?;
            std::os::unix::fs::symlink(source.join("bin/codex"), stage.path().join("installed"))?;
            Ok::<_, std::io::Error>(stage)
        })
        .await??;
        let bin = stage.path().join("package/bin");
        let mut check = tokio::process::Command::new(bin.join("codex"));
        check
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        kodosi_os::process::without_terminal(check.as_std_mut());
        if !bin.join("codex-code-mode-host").is_file()
            || !tokio::time::timeout(Duration::from_secs(60), check.status())
                .await??
                .success()
        {
            return Err(std::io::Error::other(
                "the Codex package is incomplete or does not run",
            ));
        }
        std::fs::rename(stage.path(), folder)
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
                crate::skills::CONTEXT.trim(),
            ))
            .args(["-c", "tools.update_plan.enabled=true"])
            .env_clear()
            .envs(start.variables.iter().map(|(name, value)| (name, value)))
            .current_dir(&start.directory)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        kodosi_os::process::without_terminal(command.as_std_mut());
        command.spawn()
    }

    pub(super) async fn start(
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
        let mut child = if let Some(copy) = address.packages.for_server(&start.program).await
            && let Ok(child) = spawn(&copy).inspect_err(
                |error| tracing::warn!(%error, "starting Codex from the installed package"),
            ) {
            child
        } else {
            spawn(&start.program)?
        };
        #[cfg(not(target_os = "macos"))]
        let mut child = spawn(&start.program)?;
        let complaint = tokio::spawn(last_line(child.stderr.take()));
        let pid = child
            .id()
            .ok_or_else(|| std::io::Error::other("the server ended as it started"))?;
        let group = kodosi_os::process::Group::of(pid)?;
        let mut server = Self {
            child,
            group,
            socket: socket.to_owned(),
        };
        loop {
            if kodosi_os::ipc::connect_file(socket).await.is_ok() {
                return Ok(server);
            }
            if server.child.try_wait()?.is_some() {
                let why = complaint.await.ok().flatten().unwrap_or_default();
                return Err(std::io::Error::other(format!("the server ended: {why}")));
            }
            if begun.elapsed() > START_LIMIT {
                return Err(std::io::Error::other("the server does not take programs"));
            }
            tokio::time::sleep(START_STEP).await;
        }
    }

    pub(super) async fn stop(mut self) {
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

/// The last that a program says on this pipe. It is read to its end, so that it never fills up.
async fn last_line(pipe: Option<tokio::process::ChildStderr>) -> Option<String> {
    let mut lines = Lines::new(pipe?, MOST_COMPLAINT);
    let mut last = None;
    while let Some(line) = lines.next().await {
        last = Some(line)
            .filter(|line| !line.trim_ascii().is_empty())
            .or(last);
    }
    last.map(|line| String::from_utf8_lossy(&line).into_owned())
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

#[cfg(test)]
mod tests {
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
