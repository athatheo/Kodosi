//! Navigation is opt-in per request. Only one viewer uses this worker. Close
//! each buffer after a lookup but keep the server and its workspace index warm.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncWriteExt as _, BufReader},
    process::ChildStdin,
    sync::mpsc,
    time::{Instant, sleep, sleep_until, timeout_at},
};
use url::Url;

mod tools;

use super::worker::{Answer, Folder, Reply};
use crate::agents::server::{encode_frame, read_frame};

const IDLE: Duration = Duration::from_secs(60);
const LOOKUP: Duration = Duration::from_secs(90);
const MAX_MESSAGE: usize = 4 * 1024 * 1024;
const MAX_LOCATIONS: usize = 100;

#[derive(Default)]
pub(super) struct Languages {
    active: Option<Server>,
}

#[derive(Deserialize)]
pub(super) struct Jump<'a> {
    path: &'a str,
    text: &'a str,
    line: u32,
    column: u32,
    #[serde(default)]
    implementation: bool,
}

impl Languages {
    /// Retire the index after a minute without a lookup, even when the pipe stays open.
    pub(super) async fn while_idle<T>(&mut self, work: impl Future<Output = T>) -> T {
        let Some(server) = &self.active else {
            return work.await;
        };
        tokio::pin!(work);
        tokio::select! {
            biased;
            () = sleep_until(server.until) => {
                self.active = None;
                work.await
            }
            result = &mut work => result,
        }
    }

    pub(super) async fn request(&mut self, folder: &Folder, jump: Jump<'_>) -> Answer {
        if jump.line == 0
            || jump.column == 0
            || jump.text.len() > 2 * 1024 * 1024
            || jump.text.contains('\0')
        {
            return Err("invalid".into());
        }
        let line = jump
            .text
            .split('\n')
            .nth((jump.line - 1) as usize)
            .ok_or("invalid")?;
        if (jump.column - 1) as usize > line.trim_end_matches('\r').encode_utf16().count() {
            return Err("invalid".into());
        }
        let (tool, language) = tools::for_file(jump.path)?;
        folder.open(jump.path)?;
        let deadline = Instant::now() + LOOKUP;
        let package = tools::project(&folder.root, jump.path, tool);
        let mut server = self
            .active
            .take()
            .filter(|s| s.tool == tool && Instant::now() < s.until);
        let workspace = if let Some(s) = &server
            && s.package == package
        {
            s.workspace.clone()
        } else if tool == "rust-analyzer" && package.join("Cargo.toml").is_file() {
            tools::rust_workspace(&folder.root, &package)
                .await
                .unwrap_or_else(|| package.clone())
        } else {
            package.clone()
        };
        server = server.filter(|s| s.workspace == workspace);
        loop {
            let reused = server.is_some();
            let mut active = match server.take() {
                Some(active) => active,
                None => Server::start(&workspace, tool)
                    .await
                    .map_err(|code| tools::failure(tool, code))?,
            };
            active.package.clone_from(&package);
            let result = active.jump(folder, language, &jump, deadline).await;
            if reused && result == Err("serverStart") && Instant::now() < deadline {
                // A cached server may have exited between uses. Only retry
                // the same viewer's read, and only once on a fresh process.
                continue;
            }
            if matches!(&result, Ok(_) | Err("busy" | "unsupported")) {
                active.until = Instant::now() + IDLE;
                self.active = Some(active);
            }
            return result.map_err(|code| tools::failure(tool, code));
        }
    }
}

struct Server {
    tool: &'static str,
    workspace: PathBuf,
    package: PathBuf,
    initialized: bool,
    quiescent: Option<bool>,
    _helper: tools::ServerProcess,
    input: ChildStdin,
    output: mpsc::Receiver<String>,
    id: u64,
    until: Instant,
}

impl Server {
    async fn start(root: &Path, tool: &'static str) -> Reply<Self> {
        let (mut helper, options) = tools::launch(root, tool)?;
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
            workspace: root.to_owned(),
            package: root.to_owned(),
            initialized: false,
            quiescent: None,
            input: helper.child.stdin.take().ok_or("serverStart")?,
            output,
            _helper: helper,
            id: 0,
            until: Instant::now() + IDLE,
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

    async fn initialize(&mut self, deadline: Instant) -> Reply<()> {
        // A slow initialization may finish after the first request. The
        // next lookup can continue waiting for that same reply.
        let response = self
            .receive(deadline)
            .await
            .map_err(|code| if code == "busy" { code } else { "serverStart" })?;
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
        self.input
            .write_all(encode_frame(&packet.to_string()).as_bytes())
            .await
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

    async fn receive(&mut self, deadline: Instant) -> Reply {
        while Instant::now() < deadline {
            let frame = timeout_at(deadline, self.output.recv())
                .await
                .map_err(|_| "busy")?
                .ok_or("serverStart")?;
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
    async fn lookup(&mut self, method: &str, params: Value, deadline: Instant) -> Reply {
        let started = Instant::now();
        let mut delay = Duration::from_millis(80);
        loop {
            let indexing = self.tool == "rust-analyzer" && self.quiescent != Some(true);
            self.begin(method, params.clone()).await?;
            let result = self.receive(deadline).await;
            if result == Err("busy") {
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
            sleep(delay).await;
            delay = (delay * 2).min(Duration::from_millis(500));
        }
    }

    async fn jump(
        &mut self,
        folder: &Folder,
        language: &str,
        jump: &Jump<'_>,
        deadline: Instant,
    ) -> Reply {
        if !self.initialized {
            self.initialize(deadline).await?;
        }
        let uri = Url::from_file_path(folder.root.join(jump.path)).map_err(|_| "invalid")?;
        let document = json!({"uri":uri.as_str()});
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument":{
                "uri":uri.as_str(),"languageId":language,"version":self.id,"text":jump.text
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
        Ok(json!({"locations":locations}))
    }
}

fn location(folder: &Folder, item: &Value) -> Option<Value> {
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
    let start = item
        .get("targetSelectionRange")
        .or_else(|| item.get("range"))?
        .get("start")?;
    let line = u32::try_from(start["line"].as_u64()?)
        .ok()?
        .checked_add(1)?;
    let column = u32::try_from(start["character"].as_u64()?)
        .ok()?
        .checked_add(1)?;
    Some(json!({"path":path,"line":line,"column":column}))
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
            location(&folder, &link),
            Some(json!({"path":"main file.ts","line":1,"column":3}))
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
