//! The server of the agent, which speaks JSON-RPC in lines.

use std::{io, process::Stdio, time::Duration};

use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt as _,
    process::{Child, ChildStdin, ChildStdout},
};

use super::{END, MOST_LINE};
use crate::{agents::server::Lines, text::Text};

const START: Duration = Duration::from_mins(2);

pub(super) struct Server {
    child: Child,
    group: Option<kodosi_os::process::Group>,
    input: Option<ChildStdin>,
    pub(super) output: Messages,
    /// What it said about itself.
    pub(super) started: Option<Value>,
}

impl Server {
    pub(super) async fn start(command: &[String]) -> Result<Self, Text> {
        let refused = |error: String| {
            text!(
                "{program} did not start: {error}",
                program = command[0].clone(),
                error = error
            )
        };
        let failed = |error: io::Error| refused(error.to_string());
        let mut child = tokio::process::Command::new(&command[0])
            .args(&command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(failed)?;
        let group = child
            .id()
            .and_then(|pid| kodosi_os::process::Group::of(pid).ok());
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            if let Some(group) = &group {
                group.end(true);
            }
            return Err(failed(io::ErrorKind::BrokenPipe.into()));
        };
        let mut server = Self {
            child,
            group,
            input: Some(input),
            output: Messages(Lines::new(output, MOST_LINE - 1)),
            started: None,
        };
        let hello = json!({
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                    "elicitation": {"form": {}},
                },
                "clientInfo": {"name": "kodosi", "title": "Kodosi", "version": crate::PRODUCT_VERSION},
            },
        });
        server.say(&hello).await.map_err(failed)?;
        let answer = async {
            while let Some(message) = server.output.next().await {
                if message.get("method").is_none() && message["id"] == 0 {
                    return Some(message);
                }
            }
            None
        };
        let answer = tokio::time::timeout(START, answer).await.ok().flatten();
        let mut answer = answer.ok_or_else(|| failed(io::ErrorKind::TimedOut.into()))?;
        let Some(started) = answer.get_mut("result").map(Value::take) else {
            let error = answer["error"]["message"].as_str().unwrap_or_default();
            return Err(refused(error.to_owned()));
        };
        server.started = Some(started);
        Ok(server)
    }

    pub(super) async fn say(&mut self, message: &Value) -> io::Result<()> {
        let input = self.input.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        let mut message = message.clone();
        message["jsonrpc"] = "2.0".into();
        let line = format!("{message}\n");
        input.write_all(line.as_bytes()).await?;
        input.flush().await
    }

    pub(super) async fn end(mut self) -> u8 {
        drop(self.input.take());
        let status = if let Ok(status) = tokio::time::timeout(END, self.child.wait()).await {
            status.ok()
        } else {
            if let Some(group) = &self.group {
                group.end(true);
            }
            drop(self.child.start_kill());
            self.child.wait().await.ok()
        };
        status
            .and_then(|status| status.code())
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(1)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(group) = &self.group {
            group.end(true);
        }
    }
}

pub(super) struct Messages<R = ChildStdout>(Lines<R>);

impl<R: tokio::io::AsyncRead + Unpin> Messages<R> {
    pub(super) async fn next(&mut self) -> Option<Value> {
        loop {
            let line = self.0.next().await?;
            if let Ok(message) = serde_json::from_slice::<Value>(&line)
                && message.is_object()
            {
                return Some(message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt as _;

    use super::*;

    #[tokio::test]
    async fn a_message_stays_whole_when_a_command_comes_between_its_pieces() {
        let (mut output, input) = tokio::io::duplex(128);
        let mut messages = Messages(Lines::new(input, MOST_LINE));
        output.write_all(br#"{"id":7,"result":"#).await.unwrap();
        assert!(messages.next().now_or_never().is_none());
        output.write_all(b"{}}\n{\"id\":8}\n").await.unwrap();
        drop(output);
        assert_eq!(messages.next().await, Some(json!({"id":7, "result":{}})));
        assert_eq!(messages.next().await, Some(json!({"id":8})));
    }
}
