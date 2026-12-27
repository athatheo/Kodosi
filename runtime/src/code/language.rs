//! Navigation is opt-in per request. A checkout keeps at most one idle language
//! server. If a viewer asks about unsaved text, discard the server afterwards.

use std::{path::Path, process::Stdio, time::Duration};

use kodosi_os::process::{Helper, find_executable, spawn_helper};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncWriteExt as _, BufReader},
    process::{ChildStdin, ChildStdout, Command},
    time::{Instant, sleep_until, timeout},
};
use url::Url;

use super::worker::{Folder, Reply};
use crate::agents::server::{encode_frame, read_frame};

const IDLE: Duration = Duration::from_secs(60);
const LOOKUP: Duration = Duration::from_secs(15);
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

fn tool(path: &str) -> Reply<(&'static str, &'static str)> {
    let extension = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    Ok(match extension.to_ascii_lowercase().as_str() {
        "ts" | "cts" | "mts" => ("typescript-language-server", "typescript"),
        "tsx" => ("typescript-language-server", "typescriptreact"),
        "js" | "cjs" | "mjs" => ("typescript-language-server", "javascript"),
        "jsx" => ("typescript-language-server", "javascriptreact"),
        "rs" => ("rust-analyzer", "rust"),
        "c" => ("clangd", "c"),
        "cc" | "cpp" | "cxx" | "h" | "hpp" | "hh" | "hxx" => ("clangd", "cpp"),
        "swift" => ("sourcekit-lsp", "swift"),
        "go" => ("gopls", "go"),
        "py" | "pyi" => ("pyright-langserver", "python"),
        "cs" => ("csharp-ls", "csharp"),
        "qml" => ("qmlls", "qml"),
        "kt" | "kts" => ("kotlin-language-server", "kotlin"),
        _ => return Err("unsupported"),
    })
}

impl Languages {
    pub(super) async fn idle(&mut self) {
        if let Some(server) = &self.active {
            sleep_until(server.until).await;
            self.active = None;
        } else {
            std::future::pending::<()>().await;
        }
    }

    pub(super) async fn request(&mut self, folder: &Folder, jump: Jump<'_>) -> Reply {
        if jump.line == 0
            || jump.column == 0
            || jump.text.len() > 2 * 1024 * 1024
            || jump.text.contains('\0')
        {
            return Err("invalid");
        }
        let line = jump
            .text
            .split('\n')
            .nth((jump.line - 1) as usize)
            .ok_or("invalid")?;
        if (jump.column - 1) as usize > line.trim_end_matches('\r').encode_utf16().count() {
            return Err("invalid");
        }
        let (tool, language) = tool(jump.path)?;
        let saved = folder.saved(jump.path, jump.text)?;
        // Keep ownership outside the cache throughout the transaction. Dropping
        // a cancelled, timed-out or malformed exchange also stops its children.
        let running = self
            .active
            .take()
            .filter(|s| s.tool == tool && Instant::now() < s.until);
        let work = async {
            let mut server = match running {
                Some(server) => server,
                None => Server::start(&folder.root, tool).await?,
            };
            let result = server.jump(folder, language, &jump).await?;
            if saved {
                server.until = Instant::now() + IDLE;
                self.active = Some(server);
            }
            Ok(result)
        };
        timeout(LOOKUP, work).await.unwrap_or(Err("busy"))
    }
}

struct Server {
    tool: &'static str,
    _helper: Helper,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
    until: Instant,
}

impl Server {
    async fn start(root: &Path, tool: &'static str) -> Reply<Self> {
        let (program, args) = if tool == "typescript-language-server" {
            super::tools::typescript().ok_or("noServer")?
        } else {
            let program = find_executable(tool)
                .filter(|path| path.is_absolute())
                .ok_or("noServer")?;
            let args = match tool {
                "pyright-langserver" => vec!["--stdio".into()],
                "clangd" => vec!["--background-index=false".into(), "-j=2".into()],
                _ => Vec::new(),
            };
            (program, args)
        };
        let mut helper = spawn_helper(
            Command::new(program)
                .args(args)
                .current_dir(root)
                .env("RUSTUP_AUTO_INSTALL", "0")
                .env("CARGO_NET_OFFLINE", "true")
                .env("GOTOOLCHAIN", "local")
                .env("GOPROXY", "off")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        )
        .map_err(|_| "noServer")?;
        let mut server = Self {
            tool,
            input: helper.child.stdin.take().ok_or("failed")?,
            output: BufReader::new(helper.child.stdout.take().ok_or("failed")?),
            _helper: helper,
            id: 0,
            until: Instant::now() + IDLE,
        };
        let uri = Url::from_directory_path(root).map_err(|_| "invalid")?;
        let options = match tool {
            "rust-analyzer" => {
                json!({"cargo":{"buildScripts":{"enable":false}},"procMacro":{"enable":false},"checkOnSave":false})
            }
            "typescript-language-server" => {
                json!({"tsserver":{"useSyntaxServer":"never"},"disableAutomaticTypingAcquisition":true})
            }
            _ => Value::Null,
        };
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        let init = json!({
            "processId": std::process::id(),
            "rootUri": uri.as_str(),
            "workspaceFolders": [{"uri": uri.as_str(), "name": name}],
            "initializationOptions": options,
            "capabilities": {
                "general": {"positionEncodings": ["utf-16"]},
                "textDocument": {
                    "definition": {"linkSupport": true},
                    "implementation": {"linkSupport": true},
                }
            }
        });
        // A system shim on PATH can exit immediately if the toolchain is missing.
        let response = server
            .call("initialize", init)
            .await
            .map_err(|_| "noServer")?;
        if response["capabilities"]["positionEncoding"]
            .as_str()
            .is_some_and(|s| s != "utf-16")
        {
            return Err("unsupported");
        }
        server.notify("initialized", json!({})).await?;
        Ok(server)
    }

    async fn send(&mut self, packet: Value) -> Reply<()> {
        self.input
            .write_all(encode_frame(&packet.to_string()).as_bytes())
            .await
            .map_err(|_| "failed")
    }

    async fn notify(&mut self, method: &str, params: Value) -> Reply<()> {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}))
            .await
    }

    async fn call(&mut self, method: &str, params: Value) -> Reply {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}))
            .await?;
        for _ in 0..256 {
            let frame = read_frame(&mut self.output, MAX_MESSAGE)
                .await
                .map_err(|_| "failed")?
                .ok_or("failed")?;
            let mut message: Value = serde_json::from_str(&frame).map_err(|_| "failed")?;
            if message.get("method").is_some() {
                // Notifications are irrelevant here. No server-initiated writes,
                // installation, commands or workspace access are supported.
                if let Some(id) = message.get("id") {
                    self.send(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {"code": -32601, "message": "Method not found"}
                    }))
                    .await?;
                }
            } else if message["id"] == self.id {
                if message["error"]["code"] == -32601 {
                    return Err("unsupported");
                }
                if message.get("error").is_some() {
                    return Err("failed");
                }
                return Ok(message["result"].take());
            }
        }
        Err("busy")
    }

    async fn jump(&mut self, folder: &Folder, language: &str, jump: &Jump<'_>) -> Reply {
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
        let result = self
            .call(
                method,
                json!({"textDocument":document,
                    "position":{"line":jump.line-1,"character":jump.column-1}
                }),
            )
            .await?;
        self.notify("textDocument/didClose", json!({"textDocument":document}))
            .await?;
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
