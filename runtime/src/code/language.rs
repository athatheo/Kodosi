//! Navigation is opt-in per request. A checkout keeps at most one idle language
//! server. If a viewer asks about unsaved text, discard the server afterwards.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use kodosi_os::process::find_executable;
#[cfg(windows)]
use kodosi_os::process::{Helper as ServerProcess, spawn_helper as spawn_server};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncWriteExt as _, BufReader},
    process::{ChildStdin, ChildStdout, Command},
    time::{Instant, sleep, sleep_until, timeout},
};
use url::Url;

use super::worker::{Answer, Failure, Folder, Reply};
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

/// A repository can contain several independent Rust workspaces. Starting
/// rust-analyzer at an unrelated Git root can yield a healthy but empty index.
fn project(root: &Path, path: &str, tool: &str) -> PathBuf {
    if tool == "rust-analyzer" {
        let mut dir = root.join(path);
        while dir.pop() && dir.starts_with(root) {
            if dir.join("Cargo.toml").is_file() || dir.join("rust-project.json").is_file() {
                return dir;
            }
        }
    }
    root.to_owned()
}

impl Languages {
    /// A slow repository operation (including a hook) must not keep an idle
    /// server alive. Only the server is retired, never the operation.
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
        let (tool, language) = tool(jump.path)?;
        let saved = folder.saved(jump.path, jump.text)?;
        let workspace = project(&folder.root, jump.path, tool);
        // Keep ownership outside the cache throughout the transaction. Dropping
        // a cancelled, timed-out or malformed exchange also stops its children.
        let running = self
            .active
            .take()
            .filter(|s| s.tool == tool && s.workspace == workspace && Instant::now() < s.until);
        let mut initializing = running.is_none();
        let work = async {
            let mut server = match running {
                Some(server) => server,
                None => Server::start(&workspace, tool).await?,
            };
            initializing = false;
            let result = server.jump(folder, language, &jump).await;
            if saved && matches!(&result, Ok(_) | Err("busy" | "unsupported")) {
                server.until = Instant::now() + IDLE;
                self.active = Some(server);
            }
            result
        };
        match timeout(LOOKUP, work).await {
            Ok(Err("noServer")) => Err(Failure::no_server(tool)),
            Ok(answer) => answer.map_err(Failure::from),
            Err(_) if initializing => Err(Failure::no_server(tool)),
            Err(_) => Err("busy".into()),
        }
    }
}

// Windows uses a kill-on-close job. On Unix a worker can die before its
// destructors run, leaving a server and its descendants in a separate session.
// Give only the language tools a group whose leader watches a private pipe.
// No file names, programs or environment from the checkout reach the shell.
#[cfg(unix)]
struct ServerProcess {
    child: tokio::process::Child,
    _leader: tokio::process::Child,
}

#[cfg(unix)]
fn spawn_server(command: &mut Command) -> std::io::Result<ServerProcess> {
    let leader = Command::new("/bin/sh")
        .env_clear()
        .current_dir("/")
        .process_group(0)
        // The worker never writes to this pipe. EOF on drop or worker exit
        // tells the leader to stop precisely its own group (signal target 0).
        .args(["-c", "read -r unused; kill -KILL 0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let group = leader
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .ok_or_else(|| std::io::Error::other("missing language process group"))?;
    kodosi_os::process::prepare_child(command.as_std_mut());
    let child = command.process_group(group).kill_on_drop(true).spawn()?;
    Ok(ServerProcess {
        child,
        _leader: leader,
    })
}

struct Server {
    tool: &'static str,
    workspace: PathBuf,
    quiescent: Option<bool>,
    _helper: ServerProcess,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
    until: Instant,
}

impl Server {
    async fn start(root: &Path, tool: &'static str) -> Reply<Self> {
        let program = find_executable(tool)
            .filter(|path| path.is_absolute())
            .ok_or("noServer")?;
        let args: &[&str] = match tool {
            "typescript-language-server" | "pyright-langserver" => &["--stdio"],
            "clangd" => &["--background-index=false", "-j=2"],
            _ => &[],
        };
        let mut command = Command::new(program);
        #[cfg(unix)]
        if tool == "rust-analyzer" {
            // The executable lookup resolves symlinks. rustup chooses the
            // requested tool by argv[0], even when the binary is rustup.
            use std::os::unix::process::CommandExt as _;
            command.as_std_mut().arg0(tool);
        }
        let mut helper = spawn_server(
            command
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
            workspace: root.to_owned(),
            quiescent: None,
            input: helper.child.stdin.take().ok_or("noServer")?,
            output: BufReader::new(helper.child.stdout.take().ok_or("noServer")?),
            _helper: helper,
            id: 0,
            until: Instant::now() + IDLE,
        };
        let uri = Url::from_directory_path(root).map_err(|_| "invalid")?;
        let options = match tool {
            "rust-analyzer" => {
                json!({
                    "cargo": {"buildScripts": {"enable": false}},
                    "procMacro": {"enable": false},
                    "checkOnSave": false,
                    "cachePriming": {"enable": false}
                })
            }
            "typescript-language-server" => {
                json!({
                    "tsserver": {"useSyntaxServer": "never"},
                    "disableAutomaticTypingAcquisition": true
                })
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
                "experimental": {"serverStatusNotification": tool == "rust-analyzer"},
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
        if !response["capabilities"].is_object() {
            return Err("noServer");
        }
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
            .map_err(|_| "noServer")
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
                .map_err(|_| "noServer")?
                .ok_or("noServer")?;
            let mut message: Value = serde_json::from_str(&frame).map_err(|_| "noServer")?;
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
    async fn lookup(&mut self, method: &str, params: Value) -> Reply {
        let started = Instant::now();
        let mut delay = Duration::from_millis(80);
        loop {
            let indexing = self.tool == "rust-analyzer" && self.quiescent != Some(true);
            let result = self.call(method, params.clone()).await;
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
            if started.elapsed() >= Duration::from_secs(8) {
                return Err("busy");
            }
            sleep(delay).await;
            delay = (delay * 2).min(Duration::from_millis(500));
        }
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
        let response = self
            .lookup(
                method,
                json!({"textDocument":document,
                    "position":{"line":jump.line-1,"character":jump.column-1}
                }),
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
