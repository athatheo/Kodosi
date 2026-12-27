//! Choose and start a locally installed language server in its own process group.
//! Only tools from the session's shell are eligible.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[cfg(windows)]
pub(super) use kodosi_os::process::Helper as ServerProcess;
use kodosi_os::process::find_executable;
#[cfg(windows)]
use kodosi_os::process::spawn_helper as spawn_server;
use serde_json::{Value, json};
use tokio::{io::AsyncReadExt as _, process::Command, time::timeout};

use super::super::worker::{Failure, Reply};

pub(super) fn for_file(path: &str) -> Reply<(&'static str, &'static str)> {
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
pub(super) fn project(root: &Path, path: &str, tool: &str) -> PathBuf {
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

/// Cargo understands explicit and implicit workspace membership. This
/// subcommand only locates a manifest, without building or fetching packages.
pub(super) async fn rust_workspace(root: &Path, package: &Path) -> Option<PathBuf> {
    let mut cargo = command("cargo")?;
    let mut helper = spawn_server(
        cargo
            .args(["locate-project", "--workspace", "--message-format", "plain"])
            .current_dir(package)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .ok()?;
    let output = async {
        let mut bytes = Vec::new();
        helper
            .child
            .stdout
            .take()?
            .take(4097)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        if bytes.len() > 4096 || !helper.child.wait().await.ok()?.success() {
            return None;
        }
        let manifest = Path::new(str::from_utf8(&bytes).ok()?.trim_end());
        let workspace = kodosi_os::fs::canonicalize(manifest.parent()?).ok()?;
        (workspace.starts_with(root) && package.starts_with(&workspace)).then_some(workspace)
    };
    timeout(Duration::from_secs(3), output).await.ok()?
}

/// Never allow a missing or invalid tool to fall back to the checkout's
/// node_modules. Support a global npm bin directory and a separate PATH entry.
fn typescript(root: &Path, program: &Path) -> Option<PathBuf> {
    let adjacent = program
        .ancestors()
        .find(|dir| dir.ends_with("node_modules"))
        .map(|modules| modules.join("typescript"));
    let shim = program.parent()?.join("node_modules/typescript");
    let from_path =
        find_executable("tsserver").and_then(|path| Some(path.parent()?.parent()?.to_owned()));
    [adjacent, Some(shim), from_path]
        .into_iter()
        .flatten()
        .find_map(|dir| {
            let script = kodosi_os::fs::canonicalize(&dir.join("lib/tsserver.js")).ok()?;
            if script.starts_with(root) || !script.is_file() || !script.ends_with("lib/tsserver.js")
            {
                return None;
            }
            let package = script.parent()?.parent()?.join("package.json");
            let file = std::fs::File::open(package).ok()?;
            let info: Value = serde_json::from_reader(std::io::Read::take(file, 64 * 1024)).ok()?;
            let version = info["version"].as_str()?;
            (info["name"] == "typescript" && semver::Version::parse(version).is_ok())
                .then_some(script)
        })
}

fn command(tool: &'static str) -> Option<Command> {
    let program = find_executable(tool).filter(|path| path.is_absolute())?;
    let mut command = Command::new(program);
    #[cfg(unix)]
    if matches!(tool, "cargo" | "rust-analyzer") {
        // rustup selects its tool from argv[0], even via a resolved symlink.
        use std::os::unix::process::CommandExt as _;
        command.as_std_mut().arg0(tool);
    }
    command
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env("CARGO_NET_OFFLINE", "true");
    Some(command)
}

pub(super) fn failure(tool: &'static str, code: &'static str) -> Failure {
    match code {
        "noServer" => Failure::tool(
            code,
            match tool {
                "pyright-langserver" => "pyright",
                "typescript-language-server" => "typescript-language-server + typescript",
                _ => tool,
            },
        ),
        "noTypeScript" => Failure::tool("noServer", "typescript"),
        "serverStart" => Failure::tool(code, tool),
        _ => code.into(),
    }
}

pub(super) fn launch(root: &Path, tool: &'static str) -> Reply<(ServerProcess, Value)> {
    let mut command = command(tool).ok_or("noServer")?;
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
            let script = typescript(root, Path::new(command.as_std().get_program()))
                .ok_or("noTypeScript")?;
            json!({
                "tsserver": {"path": script, "useSyntaxServer": "never"},
                "disableAutomaticTypingAcquisition": true
            })
        }
        _ => Value::Null,
    };
    let args: &[&str] = match tool {
        "typescript-language-server" | "pyright-langserver" => &["--stdio"],
        "clangd" => &["--background-index=false", "-j=2"],
        _ => &[],
    };
    let helper = spawn_server(
        command
            .args(args)
            .current_dir(root)
            .env("GOTOOLCHAIN", "local")
            .env("GOPROXY", "off")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .map_err(|_| "serverStart")?;
    Ok((helper, options))
}

// Windows uses a kill-on-close job. On Unix a worker can die before its
// destructors run, leaving a server and its descendants in a separate session.
// Give only the language tools a group whose leader watches a private pipe.
// No file names, programs or environment from the checkout reach the shell.
#[cfg(unix)]
pub(super) struct ServerProcess {
    pub(super) child: tokio::process::Child,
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
