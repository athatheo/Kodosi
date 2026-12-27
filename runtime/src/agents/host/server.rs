//! An agent's program that answers over its pipes, such as Codex's app server.

use std::{io, path::Path, process::Stdio, time::Duration};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    process::{ChildStdin, ChildStdout},
};

use super::{Runner, shell::quiet_command};
use crate::agents::Agent;

const ANSWER_TIME: Duration = Duration::from_secs(20);
const END_GRACE: Duration = Duration::from_secs(2);
/// More than any answer needs. Codex tells a page of a conversation with all that its commands printed.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const MAX_HEADER: u64 = 1024;
/// Let the server finish loading settings and indexing conversations even if its Codex
/// client has left. Interrupting an upgrade can block the whole account for fifteen minutes.
pub(crate) const CODEX_START: Duration = Duration::from_mins(5);
pub(crate) const CODEX_SERVER: &[&str] = &["app-server"];
pub(crate) const COPILOT_SERVER: &[&str] = &["--server", "--stdio", "--no-auto-update"];

pub(crate) fn codex_hello() -> Value {
    let client = json!({"name": "kodosi", "title": "Kodosi", "version": env!("CARGO_PKG_VERSION")});
    json!({"method": "initialize", "id": 0, "params": {"clientInfo": client}})
}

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

// A command or a permission reply can win select! halfway through provider output.
// Keep the partial line and its size check with the reader across cancelled reads.
pub(crate) struct Lines<R> {
    reader: BufReader<R>,
    bytes: Vec<u8>,
    limit: usize,
    skipping: bool,
}

impl<R: tokio::io::AsyncRead + Unpin> Lines<R> {
    pub(crate) fn new(output: R, limit: usize) -> Self {
        Self {
            reader: BufReader::new(output),
            bytes: Vec::new(),
            limit,
            skipping: false,
        }
    }

    pub(crate) async fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            let buffer = self.reader.fill_buf().await.ok()?;
            if buffer.is_empty() {
                let rest = std::mem::take(&mut self.bytes);
                return (!rest.is_empty()).then_some(rest);
            }
            let end = buffer.iter().position(|byte| *byte == b'\n');
            let count = end.unwrap_or(buffer.len());
            if !self.skipping {
                if self.bytes.len() + count > self.limit {
                    self.bytes.clear();
                    self.skipping = true;
                } else {
                    self.bytes.extend_from_slice(&buffer[..count]);
                }
            }
            self.reader.consume(count + usize::from(end.is_some()));
            if end.is_some() && !std::mem::take(&mut self.skipping) {
                return Some(std::mem::take(&mut self.bytes));
            }
        }
    }
}

/// A program of an agent that says something over its pipes.
pub(super) struct Process {
    agent: Agent,
    helper: kodosi_os::process::Helper,
    input: Option<ChildStdin>,
    output: Lines<ChildStdout>,
    asked: u64,
}

impl Process {
    /// Without `asked`, the program says what it has to say by itself.
    pub(super) fn start(
        agent: Agent,
        runner: &Runner,
        home: &Path,
        arguments: &[&str],
        asked: bool,
    ) -> Result<Self, String> {
        let mut command = quiet_command(&runner.program, runner.path.as_deref());
        command
            .args(arguments)
            .current_dir(home)
            .env("COPILOT_AUTO_UPDATE", "false");
        if asked {
            command.stdin(Stdio::piped());
        }
        if let Some((_, variable)) = agent.known().home {
            command.env_remove(variable);
        }
        for (name, value) in &runner.variables {
            command.env(name, value);
        }
        let mut helper = kodosi_os::process::spawn_helper(&mut command)
            .map_err(|error| format!("{} did not start: {error}", agent.label()))?;
        let output = helper.child.stdout.take();
        let output = output.ok_or_else(|| format!("{} gave no output.", agent.label()))?;
        Ok(Self {
            agent,
            input: helper.child.stdin.take(),
            helper,
            output: Lines::new(output, MAX_MESSAGE),
            asked: 0,
        })
    }

    pub(super) async fn finish(mut self) {
        drop(self.input.take());
        drop(tokio::time::timeout(END_GRACE, self.helper.wait()).await);
    }

    pub(super) async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.asked += 1;
        let id = self.asked;
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.send(&encode_frame(&body.to_string())).await?;
        loop {
            let frame = read_frame(&mut self.output.reader, MAX_MESSAGE)
                .await
                .map_err(|error| error.to_string())?
                .ok_or_else(|| self.ended())?;
            let message = serde_json::from_str(&frame).map_err(|error| error.to_string())?;
            if let Some(answer) = answer(message, id) {
                return answer;
            }
        }
    }

    pub(super) async fn line_answer(&mut self, id: u64) -> Result<Value, String> {
        loop {
            if let Some(answer) = answer(self.line().await?, id) {
                return answer;
            }
        }
    }

    pub(super) async fn line(&mut self) -> Result<Value, String> {
        while let Some(line) = self.output.next().await {
            if let Ok(message) = serde_json::from_slice(&line) {
                return Ok(message);
            }
        }
        Err(self.ended())
    }

    pub(super) async fn send_line(&mut self, message: &Value) -> Result<(), String> {
        self.send(&format!("{message}\n")).await
    }

    async fn send(&mut self, text: &str) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("The agent takes no input.")?;
        let sent = async {
            input.write_all(text.as_bytes()).await?;
            input.flush().await
        };
        sent.await.map_err(|error: io::Error| error.to_string())
    }

    fn ended(&self) -> String {
        format!("{} ended without an answer.", self.agent.label())
    }
}

/// What a program says, unless it takes too long.
pub(super) async fn in_time<T>(
    agent: Agent,
    saying: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let said = tokio::time::timeout(ANSWER_TIME, saying).await;
    said.unwrap_or_else(|_| Err(format!("{} did not answer in time.", agent.label())))
}

fn answer(mut message: Value, id: u64) -> Option<Result<Value, String>> {
    if message.get("method").is_some() || message["id"] != id {
        return None;
    }
    Some(match message.get("error") {
        Some(error) => {
            let reason = error["message"].as_str();
            Err(reason
                .unwrap_or("The agent refused the request.")
                .to_owned())
        }
        None => Ok(message["result"].take()),
    })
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
