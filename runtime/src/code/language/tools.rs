//! Choose and start a locally installed language server in its own process group.
//! Only tools from the session's shell are eligible.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[cfg(windows)]
pub(super) use kodosi_os::process::Helper as ServerProcess;
use kodosi_os::process::find_executables_in;
#[cfg(windows)]
use kodosi_os::process::spawn_helper as spawn_server;
use serde_json::{Value, json};
use tokio::{io::AsyncReadExt as _, process::Command, time::timeout};

use super::super::worker::{Failure, Reply};

// One table selects both the protocol language and the search scope.
// Related dialects (e.g. TSX and JavaScript) share a server and definitions.
const LANGUAGES: &[(&str, &str, &[&str])] = &[
    (
        "typescript-language-server",
        "typescript",
        &["ts", "cts", "mts"],
    ),
    ("typescript-language-server", "typescriptreact", &["tsx"]),
    (
        "typescript-language-server",
        "javascript",
        &["js", "cjs", "mjs"],
    ),
    ("typescript-language-server", "javascriptreact", &["jsx"]),
    ("rust-analyzer", "rust", &["rs"]),
    ("clangd", "c", &["c"]),
    (
        "clangd",
        "cpp",
        &["cc", "cpp", "cxx", "h", "hpp", "hh", "hxx"],
    ),
    ("sourcekit-lsp", "swift", &["swift"]),
    ("gopls", "go", &["go"]),
    ("pyright-langserver", "python", &["py", "pyi"]),
    ("csharp-ls", "csharp", &["cs"]),
    ("qmlls", "qml", &["qml"]),
    ("kotlin-language-server", "kotlin", &["kt", "kts"]),
];

const RUST_ALLOCATOR: &str = "_RJEM_MALLOC_CONF";

pub(super) fn for_file(path: &str) -> Reply<(&'static str, &'static str)> {
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .ok_or("unsupported")?;
    LANGUAGES
        .iter()
        .find(|(_, _, extensions)| extensions.iter().any(|e| ext.eq_ignore_ascii_case(e)))
        .map(|&(tool, language, _)| (tool, language))
        .ok_or("unsupported")
}

pub(super) fn patterns(tool: &str) -> Vec<String> {
    LANGUAGES
        .iter()
        .filter(|(server, _, _)| *server == tool)
        .flat_map(|(_, _, extensions)| extensions.iter().map(|ext| format!("*.{ext}")))
        .collect()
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
    let mut cargo = command(root, "cargo")?;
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

// A shell can add the project's bin directory to PATH. Exclude applications in
// the checkout when somebody clicks a name.
fn installed(root: &Path, name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    find_executables_in(name, &path)
        .filter_map(|file| kodosi_os::fs::canonicalize(&file).ok())
        .find(|file| file.is_absolute() && !file.starts_with(root))
}

fn typescript(root: &Path, entry: &Path, script: &str) -> Option<(PathBuf, semver::Version)> {
    let adjacent = entry
        .ancestors()
        .find(|dir| dir.ends_with("node_modules"))
        .map(|modules| modules.join("typescript"));
    let shim = entry.parent()?.join("node_modules/typescript");
    let direct = entry.parent()?.parent()?.to_owned();
    [Some(direct), adjacent, Some(shim)]
        .into_iter()
        .flatten()
        .find_map(|dir| {
            let file = kodosi_os::fs::canonicalize(&dir.join(script)).ok()?;
            if file.starts_with(root) || !file.is_file() || !file.ends_with(script) {
                return None;
            }
            let package = file.parent()?.parent()?.join("package.json");
            let info: Value = serde_json::from_reader(std::io::Read::take(
                std::fs::File::open(package).ok()?,
                64 * 1024,
            ))
            .ok()?;
            let version = semver::Version::parse(info["version"].as_str()?).ok()?;
            (info["name"] == "typescript").then_some((file, version))
        })
}

// TypeScript 7 ships an LSP server. Check package metadata without
// executing a version probe or inspecting the checkout's node_modules.
fn typescript_server(root: &Path) -> Option<(Command, Value)> {
    if let Some(mut tsc) = command(root, "tsc")
        && let Some((_, version)) =
            typescript(root, Path::new(tsc.as_std().get_program()), "bin/tsc")
        && version.major >= 7
    {
        tsc.arg("--lsp");
        return Some((tsc, Value::Null));
    }
    let server = command(root, "typescript-language-server")?;
    let (script, _) = typescript(
        root,
        Path::new(server.as_std().get_program()),
        "lib/tsserver.js",
    )
    .or_else(|| typescript(root, &installed(root, "tsserver")?, "lib/tsserver.js"))?;
    Some((
        server,
        json!({
            "tsserver": {"path": script, "useSyntaxServer":"never"},
            "disableAutomaticTypingAcquisition": true
        }),
    ))
}

fn command(root: &Path, tool: &'static str) -> Option<Command> {
    let program = installed(root, tool)?;
    let mut command = Command::new(program);
    // Installed launchers can themselves look up node or cargo.
    let path = std::env::var_os("PATH")?;
    let tools =
        std::env::split_paths(&path).filter(|dir| dir.is_absolute() && !dir.starts_with(root));
    command.env("PATH", std::env::join_paths(tools).ok()?);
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
                "typescript-language-server" => "TypeScript 7",
                _ => tool,
            },
        ),
        "serverStart" if tool == "typescript-language-server" => Failure::tool(code, "TypeScript"),
        "serverStart" => Failure::tool(code, tool),
        _ => code.into(),
    }
}

pub(super) fn launch(
    root: &Path,
    workspace: &Path,
    tool: &'static str,
) -> Reply<(ServerProcess, Value)> {
    let standard = || command(root, tool).ok_or("noServer");
    let (mut command, options) = match tool {
        "typescript-language-server" => typescript_server(root).ok_or("noServer")?,
        "rust-analyzer" => {
            // Code only requests locations. Background diagnostics and cache
            // priming compete with interactive lookups in other workspaces.
            let options = json!({
                "cargo": {"buildScripts": {"enable": false}},
                "procMacro": {"enable": false},
                "checkOnSave": false,
                "diagnostics": {"enable": false},
                "cachePriming": {"enable": false},
                "numThreads": 2
            });
            let mut command = standard()?;
            // Hand freed memory back at once and keep two arenas. The index of
            // a large workspace is what takes the memory. This trims what the
            // allocator holds on top of it, where the server uses jemalloc.
            if std::env::var_os(RUST_ALLOCATOR).is_none() {
                command.env(
                    RUST_ALLOCATOR,
                    "dirty_decay_ms:0,muzzy_decay_ms:0,narenas:2",
                );
            }
            (command, options)
        }
        _ => (standard()?, Value::Null),
    };
    let args: &[&str] = match tool {
        "typescript-language-server" | "pyright-langserver" => &["--stdio"],
        "clangd" => &["--background-index=false", "-j=2"],
        _ => &[],
    };
    let helper = spawn_server(
        command
            .args(args)
            .current_dir(workspace)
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
        // The worker leaves this pipe open without writing to it. EOF on drop or
        // worker exit tells the leader to stop precisely its own group (signal
        // target 0).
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
