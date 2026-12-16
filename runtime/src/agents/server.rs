use std::{io, path::Path, process::Stdio, time::Duration};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    process::{Child, ChildStdin, ChildStdout},
};

use super::{Agent, Runner};

const END_GRACE: Duration = Duration::from_secs(2);
const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_HEADER: u64 = 1024;
pub(crate) const COPILOT_SERVER: &[&str] = &["--server", "--stdio", "--no-auto-update"];

pub(crate) fn encode_frame(body: &str) -> String {
    format!("Content-Length: {}\r\n\r\n{body}", body.len())
}

pub(crate) async fn read_frame(
    reader: &mut (impl AsyncBufRead + Unpin),
    limit: usize,
) -> io::Result<Option<String>> {
    let mut length = None;
    let mut headers = reader.take(MAX_HEADER);
    let mut line = String::new();
    loop {
        line.clear();
        if headers.read_line(&mut line).await? == 0 {
            if headers.limit() == 0 || length.is_some() {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            return Ok(None);
        }
        let header = line.trim();
        if header.is_empty() {
            if let Some(length) = length {
                let mut body = vec![0; length];
                headers.into_inner().read_exact(&mut body).await?;
                return String::from_utf8(body).map(Some).map_err(io::Error::other);
            }
        } else if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            let size = value.trim().parse::<usize>().map_err(io::Error::other)?;
            if length.is_some() || size > limit {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            length = Some(size);
        }
    }
}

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
            .stdin(if agent == Agent::Claude {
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

    pub(super) async fn request(
        &mut self,
        agent: Agent,
        id: u64,
        method: &str,
    ) -> Result<Value, String> {
        self.request_with(agent, id, method, json!({})).await
    }

    pub(super) async fn request_with(
        &mut self,
        agent: Agent,
        id: u64,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let body =
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        self.send(encode_frame(&body).as_bytes()).await?;
        loop {
            let frame = read_frame(&mut self.output, MAX_MESSAGE)
                .await
                .map_err(|error| error.to_string())?
                .ok_or_else(|| ended(agent))?;
            let message = serde_json::from_str(&frame).map_err(|error| error.to_string())?;
            if let Some(result) = answer(&message, id)? {
                return Ok(result);
            }
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn consecutive_replies_keep_their_byte_boundaries_and_respect_the_consumers_limit() {
        let words = ["你好", "Ready ☀️", "γεια"];
        let wire: String = words.iter().map(|text| encode_frame(text)).collect();
        for capacity in 1..=wire.len() {
            let mut input = BufReader::with_capacity(capacity, wire.as_bytes());
            for text in words {
                assert_eq!(
                    read_frame(&mut input, text.len()).await.unwrap().as_deref(),
                    Some(text)
                );
            }
            assert!(read_frame(&mut input, 1024).await.unwrap().is_none());
        }
        let mut input = wire.as_bytes();
        assert!(read_frame(&mut input, words[0].len() - 1).await.is_err());
    }
}
