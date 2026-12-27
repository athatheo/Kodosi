//! Framed LSP transport and document lifetime. The server sees a private
//! buffer only between didOpen and didClose, even for cancelled lookups.
use std::{path::Path, time::Duration};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncWriteExt as _, BufReader},
    process::ChildStdin,
    sync::mpsc,
    time::{Instant, sleep, timeout, timeout_at},
};
use url::Url;

use super::{Folder, Place, Query, tools};
use crate::{
    agents::server::{encode_frame, read_frame},
    code::worker::Reply,
};

const MAX_MESSAGE: usize = 4 * 1024 * 1024;
const MAX_LOCATIONS: usize = 100;

pub(super) struct Server {
    tool: &'static str,
    initialized: bool,
    quiescent: Option<bool>,
    helper: tools::ServerProcess,
    input: ChildStdin,
    output: mpsc::Receiver<String>,
    id: u64,
}

impl Server {
    pub(super) async fn exited(&mut self) {
        drop(self.helper.child.wait().await);
    }

    pub(super) async fn start(checkout: &Path, root: &Path, tool: &'static str) -> Reply<Self> {
        let (mut helper, options) = tools::launch(checkout, root, tool)?;
        // Never interrupt a partial Content-Length frame when a lookup times
        // out. A bounded reader keeps the next request on a packet boundary.
        let mut reader = BufReader::new(helper.child.stdout.take().ok_or("serverStart")?);
        let (frames, output) = mpsc::channel(1);
        tokio::spawn(async move {
            while let Ok(Some(frame)) = read_frame(&mut reader, MAX_MESSAGE).await {
                if frames.send(frame).await.is_err() {
                    break;
                }
            }
        });
        let mut server = Self {
            tool,
            initialized: false,
            quiescent: None,
            input: helper.child.stdin.take().ok_or("serverStart")?,
            output,
            helper,
            id: 0,
        };
        let uri = Url::from_directory_path(root).map_err(|_| "invalid")?;
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        let init = json!({
            "processId": std::process::id(),
            "rootUri": uri.as_str(),
            "workspaceFolders": [{"uri": uri.as_str(), "name": name}],
            "initializationOptions": options,
            "capabilities": {
                "general": {"positionEncodings": ["utf-16"]},
                "experimental": {"serverStatusNotification": tool == "rust-analyzer"},
                "textDocument": {
                    "definition": {"linkSupport": true},
                    "implementation": {"linkSupport": true},
                }
            }
        });
        server.begin("initialize", init).await?;
        Ok(server)
    }

    async fn initialize(&mut self, query: &Query<'_>, deadline: Instant) -> Reply<()> {
        // A slow initialization may finish after the first request. The
        // next lookup can continue waiting for that same reply.
        let response = self.receive(query, deadline).await.map_err(|code| {
            if matches!(code, "busy" | "cancelled") {
                code
            } else {
                "serverStart"
            }
        })?;
        if !response["capabilities"].is_object() {
            return Err("serverStart");
        }
        if response["capabilities"]["positionEncoding"]
            .as_str()
            .is_some_and(|s| s != "utf-16")
        {
            return Err("serverStart");
        }
        self.notify("initialized", json!({})).await?;
        self.initialized = true;
        Ok(())
    }

    async fn send(&mut self, packet: Value) -> Reply<()> {
        // A server that stopped reading must not stall every subsequent
        // jump. Discard its pipe entirely after an incomplete write.
        let frame = encode_frame(&packet.to_string());
        timeout(
            Duration::from_secs(3),
            self.input.write_all(frame.as_bytes()),
        )
        .await
        .map_err(|_| "serverStart")?
        .map_err(|_| "serverStart")
    }

    async fn notify(&mut self, method: &str, params: Value) -> Reply<()> {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}))
            .await
    }

    async fn begin(&mut self, method: &str, params: Value) -> Reply<()> {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}))
            .await
    }

    async fn receive(&mut self, query: &Query<'_>, deadline: Instant) -> Reply {
        while Instant::now() < deadline {
            let frame = tokio::select! {
                biased;
                () = query.cancelled() => return Err("cancelled"),
                frame = timeout_at(deadline, self.output.recv()) => frame.map_err(|_| "busy")?.ok_or("serverStart")?,
            };
            let mut message: Value = serde_json::from_str(&frame).map_err(|_| "serverStart")?;
            if message["method"] == "experimental/serverStatus" && self.tool == "rust-analyzer" {
                self.quiescent = message["params"]["quiescent"].as_bool();
            } else if message.get("method").is_some() {
                // No server-initiated writes, installation, commands or workspace
                // access are supported.
                if let Some(id) = message.get("id") {
                    self.send(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {"code": -32601, "message": "Method not found"}
                    }))
                    .await?;
                }
            } else if message["id"] == self.id {
                if let Some(error) = message.get("error") {
                    return Err(match error["code"].as_i64() {
                        Some(-32601) => "unsupported",
                        Some(-32801 | -32802) => "retry",
                        _ => "failed",
                    });
                }
                return Ok(message["result"].take());
            }
        }
        Err("busy")
    }

    /// ContentModified and ServerCancelled are transient. A cold rust-analyzer
    /// can also answer with no locations until its first workspace load ends.
    /// Keep the same open document and retry only the navigation request.
    async fn lookup(
        &mut self,
        query: &Query<'_>,
        method: &str,
        params: Value,
        deadline: Instant,
    ) -> Reply {
        let started = Instant::now();
        let mut delay = Duration::from_millis(80);
        loop {
            let indexing = self.tool == "rust-analyzer" && self.quiescent != Some(true);
            self.begin(method, params.clone()).await?;
            let result = self.receive(query, deadline).await;
            if matches!(result, Err("busy" | "cancelled")) {
                self.notify("$/cancelRequest", json!({"id":self.id}))
                    .await?;
            }
            match &result {
                Err("retry") => (),
                Ok(value)
                    if (indexing || self.quiescent == Some(false))
                        && (value.is_null() || value.as_array().is_some_and(Vec::is_empty)) =>
                {
                    // Older servers may not implement serverStatus.
                    if self.quiescent.is_none() && started.elapsed() >= Duration::from_secs(2) {
                        return result;
                    }
                }
                _ => return result,
            }
            if Instant::now() + delay >= deadline {
                return Err("busy");
            }
            tokio::select! {
                () = query.cancelled() => return Err("cancelled"),
                () = sleep(delay) => (),
            }
            delay = (delay * 2).min(Duration::from_millis(500));
        }
    }

    pub(super) async fn jump(
        &mut self,
        folder: &Folder,
        query: &Query<'_>,
        deadline: Instant,
    ) -> Reply<Vec<Place>> {
        if !self.initialized {
            self.initialize(query, deadline).await?;
        }
        let jump = &query.jump;
        let uri = Url::from_file_path(folder.root.join(jump.path)).map_err(|_| "invalid")?;
        let document = json!({"uri":uri.as_str()});
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument":{
                "uri":uri.as_str(),"languageId":query.language,"version":self.id,"text":query.text
            }}),
        )
        .await?;
        let method = if jump.implementation {
            "textDocument/implementation"
        } else {
            "textDocument/definition"
        };
        let response = self
            .lookup(
                query,
                method,
                json!({"textDocument":document,
                    "position":{"line":jump.line-1,"character":jump.column-1}
                }),
                deadline,
            )
            .await;
        self.notify("textDocument/didClose", json!({"textDocument":document}))
            .await?;
        let result = response?;
        let items = result
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(&result));
        let locations: Vec<_> = items
            .iter()
            .take(2 * MAX_LOCATIONS)
            .filter_map(|v| location(folder, v))
            .take(MAX_LOCATIONS)
            .collect();
        Ok(locations)
    }
}

fn location(folder: &Folder, item: &Value) -> Option<Place> {
    let uri = Url::parse(
        item.get("uri")
            .or_else(|| item.get("targetUri"))?
            .as_str()?,
    )
    .ok()?;
    if uri.scheme() != "file"
        || uri.host_str().is_some()
        || uri.query().is_some()
        || uri.fragment().is_some()
    {
        return None;
    }
    let file = uri.to_file_path().ok()?;
    let path = file
        .strip_prefix(&folder.root)
        .ok()?
        .to_str()?
        .replace(std::path::MAIN_SEPARATOR, "/");
    folder.open(&path).ok()?;
    let range = item
        .get("targetSelectionRange")
        .or_else(|| item.get("range"))?;
    let start = range.get("start")?;
    let line = u32::try_from(start["line"].as_u64()?)
        .ok()?
        .checked_add(1)?;
    let column = u32::try_from(start["character"].as_u64()?)
        .ok()?
        .checked_add(1)?;
    let end = &range["end"];
    let end_column = end["character"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| end["line"] == start["line"] && n >= column)
        .and_then(|n| n.checked_add(1));
    Some(Place {
        path,
        line,
        column,
        end_column,
        text: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_openable_file_targets_in_this_checkout_are_returned() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("checkout");
        std::fs::create_dir(&root).unwrap();
        let folder = Folder::new(root).unwrap();
        let target = folder.root.join("main file.ts");
        let sibling = folder.root.with_file_name("outside");
        std::fs::write(&target, "hello").unwrap();
        std::fs::write(&sibling, "unrelated").unwrap();
        let start = json!({"start":{"line":0,"character":2}});
        let url = Url::from_file_path(target).unwrap();
        let link = json!({"targetUri":url.as_str(),"targetSelectionRange":start});
        assert_eq!(
            json!(location(&folder, &link)),
            json!({"path":"main file.ts","line":1,"column":3})
        );
        let outside = Url::from_file_path(sibling).unwrap();
        for uri in [
            outside.as_str(),
            "https://example.invalid/",
            "file://elsewhere/file",
        ] {
            assert!(location(&folder, &json!({"uri":uri,"range":start})).is_none());
        }
    }
}
