use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use futures_util::future::join_all;
use reqwest::{Client, Url, redirect::Policy};
use tokio::{io::AsyncReadExt as _, sync::watch};

use super::{
    Agent, AgentTask, AgentTaskKind, AgentTaskStatus, AgentTasksReply, AgentUpdateInfo,
    AgentUpdatesReply, Launcher, accounts, shell::Facts,
};
use crate::text::Text;

const UPDATES_CACHE_LIFE: Duration = Duration::from_mins(30);
const COPILOT_VERSION_LIFE: Duration = Duration::from_secs(60);
const VERSION_TIMEOUT: Duration = Duration::from_secs(4);
const TASK_TIMEOUT: Duration = Duration::from_mins(5);
const TASK_WAIT: Duration = Duration::from_secs(12);
const HTTP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_HTTP_BYTES: usize = 256 * 1024;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
struct CachedVersion {
    canonical: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    extra_modified: Option<SystemTime>,
    read_at: Instant,
    version: Option<String>,
}

static VERSION_CACHE: OnceLock<Mutex<HashMap<Agent, CachedVersion>>> = OnceLock::new();

fn version_cache() -> &'static Mutex<HashMap<Agent, CachedVersion>> {
    VERSION_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn clear_version_cache(agent: Option<Agent>) {
    let mut cache = version_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    match agent {
        Some(agent) => {
            cache.remove(&agent);
        }
        None => cache.clear(),
    }
}

pub(super) async fn installed_versions(home: &Path, facts: &Facts) -> HashMap<Agent, String> {
    let entries = join_all(Agent::ALL.into_iter().map(|agent| async move {
        let version = installed_version(home, facts, agent).await?;
        Some((agent, version))
    }))
    .await;
    entries.into_iter().flatten().collect()
}

async fn installed_version(home: &Path, facts: &Facts, agent: Agent) -> Option<String> {
    let path = facts.executable(agent.program())?;
    let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let meta = std::fs::metadata(&canonical).ok();
    let modified = meta.as_ref().and_then(|meta| meta.modified().ok());
    let len = meta.as_ref().map_or(0, std::fs::Metadata::len);
    let extra_modified = (agent == Agent::Copilot)
        .then(|| {
            std::fs::metadata(home.join(".copilot").join("pkg"))
                .ok()
                .and_then(|meta| meta.modified().ok())
        })
        .flatten();
    {
        let cache = version_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = cache.get(&agent)
            && entry.canonical == canonical
            && entry.modified == modified
            && entry.len == len
            && entry.extra_modified == extra_modified
            && (agent != Agent::Copilot || entry.read_at.elapsed() < COPILOT_VERSION_LIFE)
        {
            return entry.version.clone();
        }
    }
    let raw = run_version(facts, &path).await;
    let version = raw.as_deref().and_then(|text| parse_version(agent, text));
    let mut cache = version_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    cache.insert(
        agent,
        CachedVersion {
            canonical,
            modified,
            len,
            extra_modified,
            read_at: Instant::now(),
            version: version.clone(),
        },
    );
    version
}

async fn run_version(facts: &Facts, program: &Path) -> Option<String> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--version")
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .env("COPILOT_AUTO_UPDATE", "false")
        .env("DISABLE_AUTOUPDATER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(path) = &facts.path {
        command.env("PATH", path);
    }
    kodosi_os::process::without_terminal(command.as_std_mut());
    let mut child = command.spawn().ok()?;
    let group = child
        .id()
        .and_then(|pid| kodosi_os::process::Group::of(pid).ok());
    let stdout = child.stdout.take()?;
    let mut output = Vec::new();
    let outcome = tokio::time::timeout(VERSION_TIMEOUT, async {
        stdout
            .take(MAX_OUTPUT_BYTES as u64 + 1)
            .read_to_end(&mut output)
            .await
            .ok()?;
        if output.len() > MAX_OUTPUT_BYTES {
            return None;
        }
        child.wait().await.ok().map(|status| status.success())
    })
    .await;
    let success = match outcome {
        Ok(Some(true)) => true,
        Ok(_) => false,
        Err(_) => {
            if let Some(group) = &group {
                group.end(true);
            }
            drop(child.start_kill());
            false
        }
    };
    success.then(|| String::from_utf8_lossy(&output).into_owned())
}

pub(crate) fn parse_version(agent: Agent, text: &str) -> Option<String> {
    if agent == Agent::Cursor {
        if let Some(stamp) = find_cursor_stamp(text) {
            return Some(stamp);
        }
    }
    for line in text.lines() {
        for word in line.split_whitespace() {
            let trimmed = word
                .trim_matches(|ch: char| {
                    matches!(ch, '(' | ')' | ',' | '.' | ';' | ':' | '"' | '\'')
                })
                .trim_start_matches('v')
                .trim_start_matches("rust-v");
            if parse_semver(trimmed).is_some() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn find_cursor_stamp(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for start in 0..bytes.len() {
        let slice = &bytes[start..];
        if slice.len() < 17 {
            break;
        }
        if slice[0..4].iter().all(u8::is_ascii_digit)
            && slice[4] == b'.'
            && slice[5..7].iter().all(u8::is_ascii_digit)
            && slice[7] == b'.'
            && slice[8..10].iter().all(u8::is_ascii_digit)
            && slice[10] == b'-'
        {
            let hash_len = slice[11..]
                .iter()
                .take_while(|byte| byte.is_ascii_hexdigit())
                .count();
            if hash_len >= 6 {
                return std::str::from_utf8(&slice[..11 + hash_len])
                    .ok()
                    .map(str::to_owned);
            }
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PrePart {
    Number(u64),
    Text(String),
}

impl Ord for PrePart {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Number(left), Self::Number(right)) => left.cmp(right),
            (Self::Number(_), Self::Text(_)) => std::cmp::Ordering::Less,
            (Self::Text(_), Self::Number(_)) => std::cmp::Ordering::Greater,
            (Self::Text(left), Self::Text(right)) => left.cmp(right),
        }
    }
}

impl PartialOrd for PrePart {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Semver {
    core: (u64, u64, u64),
    pre: Option<Vec<PrePart>>,
}

fn parse_semver(text: &str) -> Option<Semver> {
    let without_build = text.split('+').next()?;
    let (core_str, pre_str) = match without_build.split_once('-') {
        Some((core, pre)) if !pre.is_empty() => (core, Some(pre)),
        Some(_) => return None,
        None => (without_build, None),
    };
    let mut nums = core_str.split('.');
    let major = nums.next()?.parse::<u64>().ok()?;
    let minor = nums.next()?.parse::<u64>().ok()?;
    let patch = nums.next()?.parse::<u64>().ok()?;
    if nums.next().is_some() {
        return None;
    }
    let pre = match pre_str {
        Some(pre) => {
            let mut parts = Vec::new();
            for part in pre.split('.') {
                if part.is_empty()
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                {
                    return None;
                }
                if part.bytes().all(|byte| byte.is_ascii_digit()) {
                    parts.push(PrePart::Number(part.parse().ok()?));
                } else {
                    parts.push(PrePart::Text(part.to_owned()));
                }
            }
            Some(parts)
        }
        None => None,
    };
    Some(Semver {
        core: (major, minor, patch),
        pre,
    })
}

fn parse_cursor_date(stamp: &str) -> Option<((u32, u32, u32), &str)> {
    let (date, hash) = stamp.split_once('-')?;
    let mut parts = date.split('.');
    let year = parts.next()?.parse::<u32>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || hash.len() < 6 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(((year, month, day), hash))
}

pub(crate) fn is_newer(agent: Agent, installed: &str, latest: &str) -> bool {
    if installed == latest {
        return false;
    }
    if agent == Agent::Cursor
        && let (Some((inst_date, inst_hash)), Some((lat_date, lat_hash))) =
            (parse_cursor_date(installed), parse_cursor_date(latest))
    {
        return lat_date > inst_date || (lat_date == inst_date && lat_hash != inst_hash);
    }
    let (Some(inst), Some(lat)) = (parse_semver(installed), parse_semver(latest)) else {
        return false;
    };
    match lat.core.cmp(&inst.core) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (&inst.pre, &lat.pre) {
            (Some(_), None) => true,
            (None, Some(_)) | (None, None) => false,
            (Some(inst_pre), Some(lat_pre)) => lat_pre > inst_pre,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallRoute {
    Native,
    HomebrewCask,
    HomebrewFormula,
    Npm,
    Pnpm,
    Bun,
    Winget,
}

pub(crate) fn detect_route(canonical: &Path) -> InstallRoute {
    let lowered = canonical
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    if lowered.contains("/caskroom/") {
        return InstallRoute::HomebrewCask;
    }
    if lowered.contains("/cellar/") || lowered.contains("/linuxbrew/") {
        return InstallRoute::HomebrewFormula;
    }
    if lowered.contains("/.pnpm/") || lowered.contains("/pnpm/") {
        return InstallRoute::Pnpm;
    }
    if lowered.contains("/.bun/") {
        return InstallRoute::Bun;
    }
    if lowered.contains("/node_modules/")
        || lowered.contains("/.npm-global/")
        || lowered.contains("/appdata/roaming/npm/")
        || (matches!(
            canonical
                .extension()
                .and_then(|ext| ext.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("cmd" | "ps1")
        ) && canonical
            .parent()
            .is_some_and(|dir| dir.join("node_modules").is_dir()))
    {
        return InstallRoute::Npm;
    }
    if lowered.contains("/winget/") || lowered.contains("/microsoft/winget/") {
        return InstallRoute::Winget;
    }
    InstallRoute::Native
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandSpec {
    pub(crate) program: OsString,
    pub(crate) args: Vec<OsString>,
    pub(crate) env: Vec<(&'static str, String)>,
}

impl CommandSpec {
    fn new(program: impl Into<OsString>, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(OsString::from).collect(),
            env: Vec::new(),
        }
    }

    #[cfg(unix)]
    fn with_env(mut self, key: &'static str, value: String) -> Self {
        self.env.push((key, value));
        self
    }
}

fn node_package_spec(
    route: InstallRoute,
    package: &str,
    facts: &Facts,
) -> Result<CommandSpec, Text> {
    let (bin, args): (&str, Vec<&str>) = match route {
        InstallRoute::Pnpm => ("pnpm", vec!["add", "-g", package]),
        InstallRoute::Bun => ("bun", vec!["add", "-g", package]),
        _ => ("npm", vec!["install", "-g", package]),
    };
    let program = if cfg!(windows) {
        facts
            .executable(&format!("{bin}.cmd"))
            .or_else(|| facts.executable(bin))
    } else {
        facts.executable(bin)
    }
    .ok_or_else(|| text!("Install {tool} on this computer first.", tool = bin))?;
    Ok(CommandSpec::new(program, &args))
}

fn brew_spec(facts: &Facts, args: &[&str]) -> Result<CommandSpec, Text> {
    let brew = facts
        .executable("brew")
        .ok_or_else(|| text!("Install {tool} on this computer first.", tool = "Homebrew"))?;
    Ok(CommandSpec::new(brew, args))
}

pub(crate) fn install_spec(agent: Agent, home: &Path, facts: &Facts) -> Result<CommandSpec, Text> {
    #[cfg(windows)]
    {
        let _ = home;
        return match agent {
            Agent::Copilot => {
                let winget = facts.executable("winget").ok_or_else(|| {
                    text!("Install {tool} on this computer first.", tool = "winget")
                })?;
                Ok(CommandSpec::new(
                    winget,
                    &[
                        "install",
                        "--id",
                        "GitHub.Copilot",
                        "--accept-package-agreements",
                        "--accept-source-agreements",
                        "--silent",
                    ],
                ))
            }
            Agent::Opencode => node_package_spec(InstallRoute::Npm, "@opencode/cli", facts),
            Agent::Claude | Agent::Codex | Agent::Cursor | Agent::Antigravity => {
                let shell = facts
                    .executable("pwsh")
                    .or_else(|| facts.executable("powershell"))
                    .unwrap_or_else(|| PathBuf::from("powershell.exe"));
                Ok(CommandSpec::new(
                    shell,
                    &[
                        "-NoProfile",
                        "-NonInteractive",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-Command",
                        accounts::install(agent),
                    ],
                ))
            }
        };
    }
    #[cfg(unix)]
    {
        if facts.executable("curl").is_none() {
            return Err(text!(
                "Install {tool} on this computer first.",
                tool = "curl"
            ));
        }
        let shell_name = match agent {
            Agent::Codex => "sh",
            _ => "bash",
        };
        let shell = facts
            .executable(shell_name)
            .unwrap_or_else(|| PathBuf::from(format!("/bin/{shell_name}")));
        let mut spec = CommandSpec::new(shell, &["-c", accounts::install(agent)]);
        if agent == Agent::Copilot {
            spec = spec.with_env("PREFIX", home.join(".local").to_string_lossy().into_owned());
        }
        Ok(spec)
    }
}

pub(crate) fn update_spec(
    agent: Agent,
    home: &Path,
    facts: &Facts,
    executable: &Path,
    installed_version: Option<&str>,
) -> Result<CommandSpec, Text> {
    let canonical = std::fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    let route = detect_route(&canonical);
    match agent {
        Agent::Claude => match route {
            InstallRoute::HomebrewCask => brew_spec(facts, &["upgrade", "--cask", "claude-code"]),
            InstallRoute::HomebrewFormula => brew_spec(facts, &["upgrade", "claude-code"]),
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, "@anthropic-ai/claude-code@latest", facts)
            }
            InstallRoute::Native | InstallRoute::Winget => {
                Ok(CommandSpec::new(executable, &["update"]))
            }
        },
        Agent::Codex => match route {
            InstallRoute::HomebrewCask => brew_spec(facts, &["upgrade", "--cask", "codex"]),
            InstallRoute::HomebrewFormula => brew_spec(facts, &["upgrade", "codex"]),
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, "@openai/codex@latest", facts)
            }
            InstallRoute::Native | InstallRoute::Winget => {
                Ok(CommandSpec::new(executable, &["update"]))
            }
        },
        Agent::Copilot => match route {
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, "@github/copilot@latest", facts)
            }
            InstallRoute::Winget => {
                let winget = facts.executable("winget").ok_or_else(|| {
                    text!("Install {tool} on this computer first.", tool = "winget")
                })?;
                Ok(CommandSpec::new(
                    winget,
                    &[
                        "upgrade",
                        "--id",
                        "GitHub.Copilot",
                        "--accept-package-agreements",
                        "--accept-source-agreements",
                        "--silent",
                    ],
                ))
            }
            // Copilot self-updates into its own cache even on Homebrew Cask installs.
            InstallRoute::Native | InstallRoute::HomebrewCask | InstallRoute::HomebrewFormula => {
                Ok(CommandSpec::new(executable, &["update"]))
            }
        },
        Agent::Antigravity => Ok(CommandSpec::new(executable, &["update"])),
        Agent::Cursor => install_spec(Agent::Cursor, home, facts),
        Agent::Opencode => {
            let major = installed_version
                .and_then(|version| version.split('.').next()?.parse::<u32>().ok());
            match route {
                InstallRoute::HomebrewCask | InstallRoute::HomebrewFormula => {
                    brew_spec(facts, &["upgrade", "opencode"])
                }
                InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                    let pkg = if major == Some(1) {
                        "opencode-ai@latest"
                    } else {
                        "@opencode/cli@latest"
                    };
                    node_package_spec(route, pkg, facts)
                }
                InstallRoute::Native | InstallRoute::Winget => {
                    Ok(CommandSpec::new(executable, &["upgrade"]))
                }
            }
        }
    }
}

fn http_clients() -> Option<(Client, Client)> {
    let ua = format!("Kodosi/{}", crate::PRODUCT_VERSION);
    let follow = Client::builder()
        .timeout(HTTP_TIMEOUT)
        .connect_timeout(Duration::from_secs(5))
        .redirect(Policy::limited(5))
        .user_agent(&ua)
        .build()
        .ok()?;
    let no_redirect = Client::builder()
        .timeout(HTTP_TIMEOUT)
        .connect_timeout(Duration::from_secs(5))
        .redirect(Policy::none())
        .user_agent(&ua)
        .build()
        .ok()?;
    Some((follow, no_redirect))
}

async fn read_body(response: reqwest::Response) -> Option<String> {
    if !response.status().is_success() {
        return None;
    }
    let mut stream = response;
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = stream.chunk().await {
        if bytes.len().saturating_add(chunk.len()) > MAX_HTTP_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).ok()
}

async fn github_latest_tag(client: &Client, url: &str) -> Option<String> {
    let response = client.get(url).send().await.ok()?;
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()?;
    let parsed = Url::parse(location).ok()?;
    let tag = parsed.path_segments()?.next_back()?;
    (!tag.is_empty()).then(|| tag.to_owned())
}

fn claude_channel(home: &Path) -> &'static str {
    let settings = home.join(".claude").join("settings.json");
    let text = std::fs::read_to_string(settings).ok();
    let value: Option<serde_json::Value> = text
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok());
    if value
        .as_ref()
        .and_then(|value| value.get("autoUpdatesChannel"))
        .and_then(serde_json::Value::as_str)
        == Some("stable")
    {
        "stable"
    } else {
        "latest"
    }
}

fn antigravity_platform() -> Option<&'static str> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some("darwin_arm64")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some("darwin_amd64")
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some("windows_amd64")
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        Some("windows_arm64")
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        if Path::new("/lib/libc.musl-x86_64.so.1").exists() {
            Some("linux_amd64_musl")
        } else {
            Some("linux_amd64")
        }
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        if Path::new("/lib/libc.musl-aarch64.so.1").exists() {
            Some("linux_arm64_musl")
        } else {
            Some("linux_arm64")
        }
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
    )))]
    {
        None
    }
}

async fn fetch_latest_version(
    follow: &Client,
    no_redirect: &Client,
    home: &Path,
    agent: Agent,
    installed_version: Option<&str>,
) -> Option<String> {
    match agent {
        Agent::Claude => {
            let url = format!(
                "https://downloads.claude.ai/claude-code-releases/{}",
                claude_channel(home)
            );
            let body = read_body(follow.get(url).send().await.ok()?).await?;
            parse_version(Agent::Claude, &body)
        }
        Agent::Codex => {
            let tag = github_latest_tag(
                no_redirect,
                "https://github.com/openai/codex/releases/latest",
            )
            .await?;
            parse_version(Agent::Codex, &tag)
        }
        Agent::Copilot => {
            let tag = github_latest_tag(
                no_redirect,
                "https://github.com/github/copilot-cli/releases/latest",
            )
            .await?;
            parse_version(Agent::Copilot, &tag)
        }
        Agent::Antigravity => {
            let platform = antigravity_platform()?;
            let url = format!(
                "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{platform}.json"
            );
            let body = read_body(follow.get(url).send().await.ok()?).await?;
            let json: serde_json::Value = serde_json::from_str(&body).ok()?;
            parse_version(Agent::Antigravity, json.get("version")?.as_str()?)
        }
        Agent::Cursor => {
            let body =
                read_body(follow.get("https://cursor.com/install").send().await.ok()?).await?;
            find_cursor_stamp(&body)
        }
        Agent::Opencode => {
            let major = installed_version
                .and_then(|version| version.split('.').next()?.parse::<u32>().ok());
            let npm_url = if major == Some(1) {
                "https://registry.npmjs.org/opencode-ai/latest"
            } else {
                "https://registry.npmjs.org/@opencode/cli/latest"
            };
            tokio::time::timeout(HTTP_TIMEOUT, async {
                let npm = tokio::time::timeout(Duration::from_secs(4), async {
                    let response = follow.get(npm_url).send().await.ok()?;
                    let body = read_body(response).await?;
                    let json: serde_json::Value = serde_json::from_str(&body).ok()?;
                    let version = json.get("version")?.as_str()?;
                    parse_version(Agent::Opencode, version)
                })
                .await
                .ok()
                .flatten();
                if let Some(parsed) = npm {
                    return Some(parsed);
                }
                let tag = github_latest_tag(
                    no_redirect,
                    "https://github.com/anomalyco/opencode/releases/latest",
                )
                .await?;
                parse_version(Agent::Opencode, &tag)
            })
            .await
            .ok()
            .flatten()
        }
    }
}

struct TaskStore {
    revision: u64,
    tasks: HashMap<Agent, AgentTask>,
}

impl Default for TaskStore {
    fn default() -> Self {
        Self {
            revision: 0,
            tasks: HashMap::new(),
        }
    }
}

pub(super) struct AgentManager {
    tasks: Mutex<TaskStore>,
    tasks_watch: watch::Sender<u64>,
    updates: tokio::sync::Mutex<Option<(Instant, AgentUpdatesReply)>>,
}

impl Default for AgentManager {
    fn default() -> Self {
        let (tasks_watch, _) = watch::channel(0);
        Self {
            tasks: Mutex::new(TaskStore::default()),
            tasks_watch,
            updates: tokio::sync::Mutex::new(None),
        }
    }
}

impl AgentManager {
    fn snapshot(&self) -> AgentTasksReply {
        let store = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        let tasks = Agent::ALL
            .into_iter()
            .filter_map(|agent| store.tasks.get(&agent).cloned())
            .collect();
        AgentTasksReply {
            revision: store.revision,
            tasks,
        }
    }

    pub(super) async fn wait_tasks(&self, after: Option<u64>) -> AgentTasksReply {
        let mut rx = self.tasks_watch.subscribe();
        let current = *rx.borrow_and_update();
        if after == Some(current) {
            drop(tokio::time::timeout(TASK_WAIT, rx.changed()).await);
        }
        self.snapshot()
    }

    pub(super) async fn invalidate_updates(&self) {
        *self.updates.lock().await = None;
    }

    pub(super) async fn check_updates(
        &self,
        launcher: &Arc<Launcher>,
        home: &Path,
        shell: &Path,
        force: bool,
    ) -> Result<AgentUpdatesReply, String> {
        if !force {
            let guard = self.updates.lock().await;
            if let Some((at, reply)) = guard.as_ref()
                && at.elapsed() < UPDATES_CACHE_LIFE
            {
                return Ok(reply.clone());
            }
        }
        if force {
            clear_version_cache(None);
        }
        let facts = super::shell::facts(shell, force).await;
        let versions = installed_versions(home, &facts).await;
        let Some((follow, no_redirect)) = http_clients() else {
            return Err("Could not prepare network check for agent updates.".to_owned());
        };
        let home_buf = home.to_owned();
        let installed_flags: HashMap<Agent, bool> = Agent::ALL
            .into_iter()
            .map(|agent| {
                (
                    agent,
                    facts.executable(agent.program()).is_some() || facts.defines(agent.program()),
                )
            })
            .collect();
        let fetch = join_all(Agent::ALL.into_iter().map(|agent| {
            let follow = follow.clone();
            let no_redirect = no_redirect.clone();
            let home_buf = home_buf.clone();
            let executable = facts.executable(agent.program());
            let installed = installed_flags.get(&agent).copied().unwrap_or(false);
            let installed_ver = versions.get(&agent).cloned();
            async move {
                let latest_ver = if installed {
                    fetch_latest_version(
                        &follow,
                        &no_redirect,
                        &home_buf,
                        agent,
                        installed_ver.as_deref(),
                    )
                    .await
                } else {
                    None
                };
                let update_available = match (installed_ver.as_deref(), latest_ver.as_deref()) {
                    (Some(inst), Some(lat)) => is_newer(agent, inst, lat),
                    _ => false,
                };
                AgentUpdateInfo {
                    agent,
                    installed_version: installed_ver,
                    latest_version: latest_ver,
                    update_available,
                    can_update: executable.is_some(),
                }
            }
        }));
        let entries = if force {
            let (entries, _) = tokio::join!(fetch, launcher.refresh_catalog_from_facts(&facts));
            entries
        } else {
            fetch.await
        };
        self.prune_resolved_failures(&entries, &installed_flags);
        let reply = AgentUpdatesReply {
            agents: entries,
            checked_at_ms: crate::identity::now_ms(),
        };
        *self.updates.lock().await = Some((Instant::now(), reply.clone()));
        Ok(reply)
    }

    fn prune_resolved_failures(
        &self,
        updates: &[AgentUpdateInfo],
        installed_flags: &HashMap<Agent, bool>,
    ) {
        let mut store = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        let mut changed = false;
        for info in updates {
            let Some(task) = store.tasks.get(&info.agent) else {
                continue;
            };
            if task.status != AgentTaskStatus::Failed {
                continue;
            }
            let resolved = match task.kind {
                AgentTaskKind::Install => {
                    installed_flags.get(&info.agent).copied().unwrap_or(false)
                }
                AgentTaskKind::Update => {
                    info.installed_version.is_some()
                        && info.latest_version.is_some()
                        && !info.update_available
                }
            };
            if resolved {
                store.tasks.remove(&info.agent);
                changed = true;
            }
        }
        if changed {
            store.revision = store.revision.saturating_add(1);
            let rev = store.revision;
            self.tasks_watch.send_modify(|value| *value = rev);
        }
    }

    pub(super) fn start_task(
        self: &Arc<Self>,
        launcher: &Arc<Launcher>,
        home: PathBuf,
        shell: PathBuf,
        agent: Agent,
        kind: AgentTaskKind,
    ) -> AgentTasksReply {
        {
            let mut store = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
            if store
                .tasks
                .get(&agent)
                .is_some_and(|task| task.status == AgentTaskStatus::Running)
            {
                return AgentTasksReply {
                    revision: store.revision,
                    tasks: Agent::ALL
                        .into_iter()
                        .filter_map(|item| store.tasks.get(&item).cloned())
                        .collect(),
                };
            }
            store.revision = store.revision.saturating_add(1);
            let rev = store.revision;
            store.tasks.insert(
                agent,
                AgentTask {
                    agent,
                    kind,
                    status: AgentTaskStatus::Running,
                    message: None,
                },
            );
            self.tasks_watch.send_modify(|value| *value = rev);
        }
        let manager = Arc::clone(self);
        let launcher = Arc::clone(launcher);
        tokio::spawn(async move {
            let outcome = run_task(&home, &shell, agent, kind).await;
            match outcome {
                Ok(()) => {
                    clear_version_cache(Some(agent));
                    manager.invalidate_updates().await;
                    let fresh = launcher.catalog().await;
                    let note = match (kind, &fresh) {
                        (AgentTaskKind::Install, Ok(catalog))
                            if !catalog
                                .agents
                                .iter()
                                .any(|info| info.agent == agent && info.installed) =>
                        {
                            Some(installed_not_on_path_note(agent, &home))
                        }
                        _ => None,
                    };
                    if let Some(message) = note {
                        manager.finish(agent, kind, AgentTaskStatus::Failed, Some(message));
                    } else {
                        manager.finish(agent, kind, AgentTaskStatus::Done, None);
                    }
                }
                Err(message) => {
                    manager.finish(agent, kind, AgentTaskStatus::Failed, Some(message));
                }
            }
        });
        self.snapshot()
    }

    fn finish(
        &self,
        agent: Agent,
        kind: AgentTaskKind,
        status: AgentTaskStatus,
        message: Option<Text>,
    ) {
        let mut store = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        store.revision = store.revision.saturating_add(1);
        let rev = store.revision;
        store.tasks.insert(
            agent,
            AgentTask {
                agent,
                kind,
                status,
                message,
            },
        );
        self.tasks_watch.send_modify(|value| *value = rev);
    }
}

fn installed_not_on_path_note(agent: Agent, home: &Path) -> Text {
    #[cfg(unix)]
    {
        let local_bin = home.join(".local").join("bin").join(agent.program());
        if local_bin.is_file() {
            return text!(
                "{agent} installed in ~/.local/bin, which is not in this computer's PATH yet.",
                agent = agent.label()
            );
        }
    }
    #[cfg(not(unix))]
    let _ = home;
    text!(
        "{agent} finished installing, but this computer's shell cannot find it yet.",
        agent = agent.label()
    )
}

async fn run_task(
    home: &Path,
    shell: &Path,
    agent: Agent,
    kind: AgentTaskKind,
) -> Result<(), Text> {
    let facts = super::shell::facts(shell, true).await;
    let spec = match kind {
        AgentTaskKind::Install => install_spec(agent, home, &facts)?,
        AgentTaskKind::Update => {
            let executable = facts.executable(agent.program()).ok_or_else(|| {
                text!(
                    "{agent} is not installed on this computer.",
                    agent = agent.label()
                )
            })?;
            let current = installed_version(home, &facts, agent).await;
            update_spec(agent, home, &facts, &executable, current.as_deref())?
        }
    };
    let mut command = tokio::process::Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(home)
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .env("NONINTERACTIVE", "1")
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(path) = &facts.path {
        command.env("PATH", path);
    }
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    kodosi_os::process::without_terminal(command.as_std_mut());
    let mut child = command.spawn().map_err(|error| {
        tracing::warn!(%error, agent = agent.name(), ?kind, "failed to spawn agent task");
        failure_text(agent, kind)
    })?;
    let group = child
        .id()
        .and_then(|pid| kodosi_os::process::Group::of(pid).ok());
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let read_stream = |stream: Option<tokio::process::ChildStdout>| async move {
        let mut buf = Vec::new();
        if let Some(mut stream) = stream {
            let mut chunk = [0_u8; 4096];
            while let Ok(count) = stream.read(&mut chunk).await {
                if count == 0 {
                    break;
                }
                append_tail(&mut buf, &chunk[..count], MAX_OUTPUT_BYTES);
            }
        }
        buf
    };
    let read_err = |stream: Option<tokio::process::ChildStderr>| async move {
        let mut buf = Vec::new();
        if let Some(mut stream) = stream {
            let mut chunk = [0_u8; 4096];
            while let Ok(count) = stream.read(&mut chunk).await {
                if count == 0 {
                    break;
                }
                append_tail(&mut buf, &chunk[..count], MAX_OUTPUT_BYTES);
            }
        }
        buf
    };
    let result = tokio::time::timeout(TASK_TIMEOUT, async {
        let (out, err, status) = tokio::join!(read_stream(stdout), read_err(stderr), child.wait());
        (out, err, status)
    })
    .await;
    let (out, err, status) = match result {
        Ok(tuple) => tuple,
        Err(_) => {
            if let Some(group) = &group {
                group.end(true);
            }
            drop(child.start_kill());
            tracing::warn!(agent = agent.name(), ?kind, "agent task timed out");
            return Err(match kind {
                AgentTaskKind::Install => {
                    text!("Installing {agent} took too long.", agent = agent.label())
                }
                AgentTaskKind::Update => {
                    text!("Updating {agent} took too long.", agent = agent.label())
                }
            });
        }
    };
    match status {
        Ok(status) if status.success() => {
            tracing::info!(agent = agent.name(), ?kind, "agent task succeeded");
            Ok(())
        }
        Ok(status) => {
            let stderr_text = String::from_utf8_lossy(&err);
            let stdout_text = String::from_utf8_lossy(&out);
            tracing::warn!(
                agent = agent.name(),
                ?kind,
                code = ?status.code(),
                stderr = %stderr_text.trim(),
                stdout = %stdout_text.trim(),
                "agent task failed"
            );
            Err(classify_failure(agent, kind, &stderr_text, &stdout_text))
        }
        Err(error) => {
            tracing::warn!(%error, agent = agent.name(), ?kind, "agent task wait failed");
            Err(failure_text(agent, kind))
        }
    }
}

fn append_tail(buf: &mut Vec<u8>, chunk: &[u8], limit: usize) {
    if chunk.len() >= limit {
        buf.clear();
        buf.extend_from_slice(&chunk[chunk.len() - limit..]);
        return;
    }
    let total = buf.len().saturating_add(chunk.len());
    if total > limit {
        buf.drain(..total - limit);
    }
    buf.extend_from_slice(chunk);
}

fn failure_text(agent: Agent, kind: AgentTaskKind) -> Text {
    match kind {
        AgentTaskKind::Install => {
            text!("{agent} could not be installed.", agent = agent.label())
        }
        AgentTaskKind::Update => {
            text!("{agent} could not be updated.", agent = agent.label())
        }
    }
}

fn classify_failure(agent: Agent, kind: AgentTaskKind, stderr: &str, stdout: &str) -> Text {
    let combined = format!("{stderr}\n{stdout}").to_ascii_lowercase();
    if combined.contains("permission denied")
        || combined.contains("eacces")
        || combined.contains("operation not permitted")
        || combined.contains("requires elevation")
        || combined.contains("sudo")
    {
        return text!(
            "This computer did not allow changing {agent}.",
            agent = agent.label()
        );
    }
    if combined.contains("could not resolve host")
        || combined.contains("failed to connect")
        || combined.contains("network is unreachable")
        || combined.contains("timed out")
        || combined.contains("dns")
    {
        return text!(
            "Could not reach the download server for {agent}.",
            agent = agent.label()
        );
    }
    failure_text(agent, kind)
}
