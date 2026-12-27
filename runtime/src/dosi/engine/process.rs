//! The process of an agent, and the lines that go to it and come from it.

use std::{
    collections::VecDeque, ffi::OsString, path::Path, process::Stdio, sync::Arc, time::Duration,
};

use kodosi_os::process::{Group, Identity};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    process::{ChildStderr, ChildStdin, ChildStdout},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

use crate::agents::server::{Lines, encode_frame, read_frame};

const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
const STDERR_TAIL_BYTES: usize = 4 * 1024;
const LINES: usize = 64;
const END_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::dosi) enum Framing {
    Lines,
    ContentLength,
}

pub(in crate::dosi) struct Spawn<'a> {
    pub program: &'a Path,
    pub arguments: &'a [String],
    pub directory: &'a Path,
    pub path: Option<OsString>,
    pub variables: Vec<(String, OsString)>,
    pub framing: Framing,
    pub first: Option<String>,
}

pub(in crate::dosi) enum Said {
    Line(String),
    /// With the end of what it said on stderr, if it failed.
    Exited(Option<String>),
}

pub(in crate::dosi) struct Child {
    group: Option<Arc<Group>>,
    pub identity: Option<Identity>,
    input: mpsc::Sender<String>,
    said: mpsc::Receiver<Said>,
    end: CancellationToken,
}

impl Child {
    pub(in crate::dosi) fn write(&self, line: String) -> bool {
        self.input.try_send(line).is_ok()
    }

    pub(in crate::dosi) async fn hear(&mut self) -> Said {
        self.said.recv().await.unwrap_or(Said::Exited(None))
    }

    /// Asks it to end, and ends it if it does not.
    pub(in crate::dosi) fn end(&self) {
        self.end.cancel();
    }

    pub(in crate::dosi) fn end_now(&self) {
        if let Some(group) = &self.group {
            group.end(true);
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.end();
    }
}

pub(in crate::dosi) fn spawn(spawn: Spawn<'_>) -> std::io::Result<Child> {
    let mut command = tokio::process::Command::new(spawn.program);
    command
        .args(spawn.arguments)
        .current_dir(spawn.directory)
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .envs(spawn.variables)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(path) = spawn.path {
        command.env("PATH", path);
    }
    kodosi_os::process::without_terminal(command.as_std_mut());
    let mut child = command.spawn()?;
    let pid = child.id();
    let group = pid.and_then(|pid| Group::of(pid).ok()).map(Arc::new);
    let end = CancellationToken::new();
    let (input, lines) = mpsc::channel(LINES);
    if let Some(stdin) = child.stdin.take() {
        if let Some(first) = spawn.first {
            drop(input.try_send(first));
        }
        tokio::spawn(write_lines(stdin, spawn.framing, lines, end.clone()));
    }
    let (say, said) = mpsc::channel(LINES);
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (its_group, its_end, framing) = (group.clone(), end.clone(), spawn.framing);
    tokio::spawn(async move {
        let reading = read_lines(stdout, framing, &say, &its_end);
        let ending = exit(child, its_group.as_deref(), &its_end);
        let ((), tail, succeeded) = tokio::join!(reading, stderr_tail(stderr), ending);
        let error = Some(tail).filter(|tail| !succeeded && !tail.trim().is_empty());
        drop(say.send(Said::Exited(error)).await);
    });
    Ok(Child {
        group,
        identity: pid.and_then(Identity::of),
        input,
        said,
        end,
    })
}

async fn write_lines(
    mut stdin: ChildStdin,
    framing: Framing,
    mut lines: mpsc::Receiver<String>,
    end: CancellationToken,
) {
    while let Some(line) = lines.recv().await {
        let bytes = match framing {
            Framing::Lines => line + "\n",
            Framing::ContentLength => encode_frame(&line),
        };
        if stdin.write_all(bytes.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            end.cancel();
            break;
        }
    }
}

async fn read_lines(
    stdout: Option<ChildStdout>,
    framing: Framing,
    say: &mpsc::Sender<Said>,
    end: &CancellationToken,
) {
    let Some(stdout) = stdout else {
        return;
    };
    match framing {
        Framing::Lines => {
            let mut lines = Lines::new(stdout, MAX_LINE_BYTES);
            while let Some(line) = lines.next().await {
                let line = String::from_utf8_lossy_owned(line);
                if say.send(Said::Line(line)).await.is_err() {
                    break;
                }
            }
        }
        Framing::ContentLength => {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(body)) = read_frame(&mut reader, MAX_LINE_BYTES).await {
                if say.send(Said::Line(body)).await.is_err() {
                    break;
                }
            }
            // Nothing can be read after a broken frame.
            end.cancel();
        }
    }
}

/// Waits for the end, or brings it about with everything that the agent started. Says whether the
/// agent ended well by itself.
async fn exit(
    mut child: tokio::process::Child,
    group: Option<&Group>,
    end: &CancellationToken,
) -> bool {
    tokio::select! {
        status = child.wait() => {
            if let Some(group) = group {
                group.end(true);
            }
            return status.is_ok_and(|status| status.success());
        }
        () = end.cancelled() => {}
    }
    if let Some(group) = group {
        group.end(false);
        let exited = tokio::time::timeout(END_GRACE, child.wait()).await.is_ok();
        group.end(true);
        if exited {
            return false;
        }
    }
    drop(child.start_kill());
    drop(child.wait().await);
    false
}

async fn stderr_tail(stderr: Option<ChildStderr>) -> String {
    let Some(mut stderr) = stderr else {
        return String::new();
    };
    let mut tail = VecDeque::with_capacity(STDERR_TAIL_BYTES);
    let mut chunk = [0_u8; 4096];
    while let Ok(count) = stderr.read(&mut chunk).await {
        if count == 0 {
            break;
        }
        tail.extend(&chunk[..count]);
        tail.retain_back(STDERR_TAIL_BYTES);
    }
    String::from_utf8_lossy_owned(tail.into())
}

/// The folders of `path`, and the one with the `kodosi` command.
pub(in crate::dosi) fn with_kodosi(path: OsString) -> OsString {
    let command = if cfg!(windows) {
        "kodosi.exe"
    } else {
        "kodosi"
    };
    let kodosi = std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.to_path_buf()))
        .filter(|folder| folder.join(command).is_file());
    let mut folders = std::env::split_paths(&path).collect::<Vec<_>>();
    if let Some(kodosi) = kodosi
        && !folders.contains(&kodosi)
    {
        folders.push(kodosi);
    }
    std::env::join_paths(folders).unwrap_or(path)
}
