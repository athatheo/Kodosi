use std::{path::Path, process::Stdio, time::Duration};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    process::{Child, ChildStdin, ChildStdout},
};

use super::{Agent, Runner};

const END_GRACE: Duration = Duration::from_secs(2);
const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_HEADER: u64 = 1024;
/// Copilot CLI's own server, which answers JSON-RPC in framed messages and starts no
/// conversation by itself.
pub(super) const COPILOT_SERVER: &[&str] = &["--server", "--stdio", "--no-auto-update"];

/// An agent's own program that Kodosi asks for facts through its standard input and output,
/// such as its plan usage or its models. The agent signs in by itself.
pub(super) struct Process {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Process {
    pub(super) fn start(
        agent: Agent,
        runner: &Runner,
        home: &Path,
        arguments: &[&str],
    ) -> Result<Self, String> {
        let mut command = tokio::process::Command::new(&runner.program);
        command
            .args(arguments)
            .current_dir(home)
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("COPILOT_AUTO_UPDATE", "false")
            .stdin(if matches!(agent, Agent::Claude | Agent::Antigravity) {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(path) = &runner.path {
            command.env("PATH", path);
        }
        if let Some((_, variable)) = agent.home() {
            command.env_remove(variable);
        }
        for (name, value) in &runner.variables {
            command.env(name, value);
        }
        kodosi_os::process::without_terminal(command.as_std_mut());
        let mut child = command
            .spawn()
            .map_err(|error| format!("{} did not start: {error}", agent.label()))?;
        let output = child
            .stdout
            .take()
            .map(BufReader::new)
            .ok_or_else(|| format!("{} gave no output.", agent.label()))?;
        Ok(Self {
            input: child.stdin.take(),
            child,
            output,
        })
    }

    pub(super) async fn finish(mut self) {
        drop(self.input.take());
        drop(tokio::time::timeout(END_GRACE, self.child.wait()).await);
    }

    /// Asks a server that answers in framed messages, such as Copilot's.
    pub(super) async fn request(
        &mut self,
        agent: Agent,
        id: u64,
        method: &str,
    ) -> Result<Value, String> {
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {}}).to_string();
        self.send(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
            .await?;
        loop {
            let message = self.frame().await?.ok_or_else(|| ended(agent))?;
            if let Some(result) = answer(&message, id)? {
                return Ok(result);
            }
        }
    }

    /// Waits for the answer of a server that answers in lines, such as Codex's.
    pub(super) async fn line_answer(&mut self, agent: Agent, id: u64) -> Result<Value, String> {
        loop {
            let message = self.line().await?.ok_or_else(|| ended(agent))?;
            if let Some(result) = answer(&message, id)? {
                return Ok(result);
            }
        }
    }

    pub(super) async fn line(&mut self) -> Result<Option<Value>, String> {
        loop {
            let mut bytes = Vec::new();
            let read = (&mut self.output)
                .take(MAX_MESSAGE as u64 + 1)
                .read_until(b'\n', &mut bytes)
                .await
                .map_err(|error| error.to_string())?;
            if read == 0 {
                return Ok(None);
            }
            if bytes.len() > MAX_MESSAGE {
                return Err("The agent sent a message that is too long.".to_owned());
            }
            if let Ok(value) = serde_json::from_slice(&bytes) {
                return Ok(Some(value));
            }
        }
    }

    async fn frame(&mut self) -> Result<Option<Value>, String> {
        let mut length = None;
        loop {
            let mut header = Vec::new();
            let read = (&mut self.output)
                .take(MAX_HEADER)
                .read_until(b'\n', &mut header)
                .await
                .map_err(|error| error.to_string())?;
            if read == 0 {
                return Ok(None);
            }
            let header = String::from_utf8_lossy(&header);
            let header = header.trim();
            if header.is_empty() {
                if length.is_some() {
                    break;
                }
                continue;
            }
            if let Some((name, value)) = header.split_once(':')
                && name.trim().eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse::<usize>().ok();
            }
        }
        let length = length
            .filter(|length| *length <= MAX_MESSAGE)
            .ok_or_else(|| "The agent sent a message that is too long.".to_owned())?;
        let mut body = vec![0; length];
        self.output
            .read_exact(&mut body)
            .await
            .map_err(|error| error.to_string())?;
        Ok(Some(serde_json::from_slice(&body).unwrap_or_default()))
    }

    pub(super) async fn send_line(&mut self, message: &Value) -> Result<(), String> {
        self.send(format!("{message}\n").as_bytes()).await
    }

    async fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let input = self
            .input
            .as_mut()
            .ok_or_else(|| "The agent takes no input.".to_owned())?;
        input
            .write_all(bytes)
            .await
            .map_err(|error| error.to_string())?;
        input.flush().await.map_err(|error| error.to_string())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let (Some(pid), Ok(None)) = (self.child.id(), self.child.try_wait()) {
            kodosi_os::process::end_group(pid, true);
        }
    }
}

pub(super) fn ended(agent: Agent) -> String {
    format!("{} ended without an answer.", agent.label())
}

fn answer(message: &Value, id: u64) -> Result<Option<Value>, String> {
    if message.get("method").is_some() || message.get("id").and_then(Value::as_u64) != Some(id) {
        return Ok(None);
    }
    if let Some(error) = message.get("error") {
        return Err(error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("The agent refused the request.")
            .to_owned());
    }
    Ok(Some(message.get("result").cloned().unwrap_or_default()))
}
