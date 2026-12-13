mod setup;

use std::{
    cmp::Ordering,
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use futures_util::future::join_all;
use reqwest::{Client, redirect::Policy};
use semver::Version;
use tokio::{io::AsyncReadExt as _, sync::watch};

use super::{
    Agent, AgentTask, AgentTaskKind, AgentTaskStatus, AgentTasksReply, AgentUpdateInfo,
    AgentUpdatesReply, Launcher, accounts, models, shell::Facts,
};
use crate::text::{Text, without_escapes};

const NEWEST_LIFE: Duration = Duration::from_mins(30);
const PROBE_RETRY: Duration = Duration::from_mins(1);
const TASK_TIMEOUT: Duration = Duration::from_mins(5);
const TASK_WAIT: Duration = Duration::from_secs(12);
const HTTP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_HTTP_BYTES: usize = 256 * 1024;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const MOST_SAID: usize = 240;
const NAMES_A_FAILURE: [&str; 7] = [
    "error",
    "fail",
    "fatal",
    "denied",
    "not found",
    "cannot",
    "unable",
];

struct Answer {
    by: Program,
    at: Instant,
    text: Option<String>,
}

struct Newest {
    at: Instant,
    source: UpdateSource,
    installed: Option<String>,
    version: Option<String>,
}

impl Newest {
    fn applies(&self, source: UpdateSource) -> bool {
        self.at.elapsed() < NEWEST_LIFE && self.source == source
    }
}

#[derive(PartialEq, Eq)]
struct Program {
    file: PathBuf,
    changed: Option<SystemTime>,
    bytes: u64,
    package_changed: Option<SystemTime>,
}

impl Program {
    fn of(found: &Path, home: &Path, agent: Agent) -> Self {
        let file = std::fs::canonicalize(found).unwrap_or_else(|_| found.to_owned());
        let facts = std::fs::metadata(&file).ok();
        Self {
            changed: facts.as_ref().and_then(|facts| facts.modified().ok()),
            bytes: facts.as_ref().map_or(0, std::fs::Metadata::len),
            // Copilot updates itself into this folder and leaves its program file as it was.
            package_changed: (agent == Agent::Copilot)
                .then(|| {
                    std::fs::metadata(home.join(".copilot").join("pkg"))
                        .ok()?
                        .modified()
                        .ok()
                })
                .flatten(),
            file,
        }
    }
}

fn parse_version(agent: Agent, text: &str) -> Option<String> {
    if agent == Agent::Cursor
        && let Some(stamp) = find_cursor_stamp(text)
    {
        return Some(stamp);
    }
    text.split_whitespace().find_map(|word| {
        let version = word
            .trim_matches(|ch: char| matches!(ch, '(' | ')' | ',' | '.' | ';' | ':' | '"' | '\''))
            .trim_start_matches('v')
            .trim_start_matches("rust-v");
        Version::parse(version).is_ok().then(|| version.to_owned())
    })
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

fn is_newer(agent: Agent, installed: &str, newest: &str) -> bool {
    if agent == Agent::Cursor
        && let (Some((installed_day, installed_build)), Some((newest_day, newest_build))) =
            (parse_cursor_date(installed), parse_cursor_date(newest))
    {
        return newest_day > installed_day
            || (newest_day == installed_day && newest_build != installed_build);
    }
    matches!(
        (Version::parse(installed), Version::parse(newest)),
        (Ok(installed), Ok(newest)) if newest.cmp_precedence(&installed) == Ordering::Greater
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallRoute {
    Native,
    HomebrewCask,
    HomebrewFormula,
    Npm,
    Pnpm,
    Bun,
    Winget,
}

fn detect_route(executable: &Path) -> InstallRoute {
    let canonical = std::fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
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
struct CommandSpec {
    program: OsString,
    args: Vec<OsString>,
    env: Vec<(&'static str, String)>,
    typed: String,
    setup: Option<(InstallRoute, &'static str)>,
}

impl CommandSpec {
    fn new(name: &str, program: impl Into<OsString>, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(OsString::from).collect(),
            env: Vec::new(),
            setup: None,
            typed: std::iter::once(name)
                .chain(args.iter().copied())
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    fn typed_as(mut self, typed: &str) -> Self {
        typed.clone_into(&mut self.typed);
        self
    }

    async fn prepare(&mut self, facts: &Facts, agent: Agent) -> Result<(), Text> {
        if let Some((route, name)) = self.setup
            && let Some(option) =
                setup::option(route, Path::new(&self.program), name, facts, agent).await?
        {
            self.typed.push(' ');
            self.typed.push_str(&option);
            self.args.push(option.into());
        }
        Ok(())
    }

    fn with_env(mut self, key: &'static str, value: String) -> Self {
        self.env.push((key, value));
        self
    }
}

fn node_package_spec(
    route: InstallRoute,
    name: &'static str,
    tag: &str,
    facts: &Facts,
) -> Result<CommandSpec, Text> {
    let (bin, verb) = match route {
        InstallRoute::Pnpm => ("pnpm", "add"),
        InstallRoute::Bun => ("bun", "add"),
        _ => ("npm", "install"),
    };
    let program = if cfg!(windows) {
        facts
            .executable(&format!("{bin}.cmd"))
            .or_else(|| facts.executable(bin))
    } else {
        facts.executable(bin)
    }
    .ok_or_else(|| text!("Install {tool} on this computer first.", tool = bin))?;
    let mut spec = CommandSpec::new(bin, program, &[verb, "-g", &format!("{name}@{tag}")]);
    if matches!(
        name,
        "@anthropic-ai/claude-code" | "opencode-ai" | "@opencode/cli"
    ) {
        spec.setup = Some((route, name));
    }
    Ok(spec)
}

fn brew_spec(facts: &Facts, args: &[&str]) -> Result<CommandSpec, Text> {
    let brew = facts
        .executable("brew")
        .ok_or_else(|| text!("Install {tool} on this computer first.", tool = "Homebrew"))?;
    // Refresh formula and cask metadata for this explicit upgrade without
    // also upgrading Homebrew and every tap on the computer.
    Ok(CommandSpec::new("brew", brew, args)
        .with_env("HOMEBREW_NO_AUTO_UPDATE", "1".into())
        .with_env("HOMEBREW_FORCE_API_AUTO_UPDATE", "1".into())
        .with_env("HOMEBREW_API_AUTO_UPDATE_SECS", "0".into()))
}

fn install_spec(agent: Agent, home: &Path, facts: &Facts) -> Result<CommandSpec, Text> {
    let spec = installer(agent, home, facts)?;
    if spec.setup.is_some() {
        return Ok(spec);
    }
    Ok(spec.typed_as(accounts::install(agent)))
}

fn installer(agent: Agent, home: &Path, facts: &Facts) -> Result<CommandSpec, Text> {
    #[cfg(windows)]
    {
        let _ = home;
        return match agent {
            Agent::Copilot => {
                let winget = facts.executable("winget").ok_or_else(|| {
                    text!("Install {tool} on this computer first.", tool = "winget")
                })?;
                Ok(CommandSpec::new(
                    "winget",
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
            Agent::Opencode => {
                node_package_spec(InstallRoute::Npm, "@opencode/cli", "latest", facts)
            }
            Agent::Claude | Agent::Codex | Agent::Cursor | Agent::Antigravity => {
                let shell = facts
                    .executable("pwsh")
                    .or_else(|| facts.executable("powershell"))
                    .unwrap_or_else(|| PathBuf::from("powershell.exe"));
                Ok(CommandSpec::new(
                    "powershell",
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
        // Without `pipefail`, a download that fails hands the shell nothing to run, and that counts as success.
        let line = accounts::install(agent);
        let mut spec = match facts.executable("bash") {
            Some(bash) => CommandSpec::new("bash", bash, &["-o", "pipefail", "-c", line]),
            None => CommandSpec::new("sh", "/bin/sh", &["-c", line]),
        };
        if agent == Agent::Copilot {
            spec = spec.with_env("PREFIX", home.join(".local").to_string_lossy().into_owned());
        }
        Ok(spec)
    }
}

fn update_spec(
    agent: Agent,
    home: &Path,
    facts: &Facts,
    executable: &Path,
    installed: Option<&str>,
) -> Result<CommandSpec, Text> {
    let route = detect_route(executable);
    match UpdateSource::for_agent(agent, route, home, installed) {
        UpdateSource::Claude(tag) => match route {
            InstallRoute::HomebrewCask => brew_spec(facts, &["upgrade", "--cask", "claude-code"]),
            InstallRoute::HomebrewFormula => brew_spec(facts, &["upgrade", "claude-code"]),
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, "@anthropic-ai/claude-code", tag, facts)
            }
            InstallRoute::Native | InstallRoute::Winget => {
                Ok(CommandSpec::new(agent.program(), executable, &["update"]))
            }
        },
        UpdateSource::Codex => match route {
            InstallRoute::HomebrewCask => brew_spec(facts, &["upgrade", "--cask", "codex"]),
            InstallRoute::HomebrewFormula => brew_spec(facts, &["upgrade", "codex"]),
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, "@openai/codex", "latest", facts)
            }
            InstallRoute::Native | InstallRoute::Winget => {
                Ok(CommandSpec::new(agent.program(), executable, &["update"]))
            }
        },
        UpdateSource::Copilot(source) => match source {
            CopilotSource::Package(tag) => node_package_spec(route, "@github/copilot", tag, facts),
            _ if route == InstallRoute::Winget => {
                let winget = facts.executable("winget").ok_or_else(|| {
                    text!("Install {tool} on this computer first.", tool = "winget")
                })?;
                Ok(CommandSpec::new(
                    "winget",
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
            _ => Ok(CommandSpec::new(agent.program(), executable, &["update"])),
        },
        UpdateSource::Antigravity => Ok(CommandSpec::new(agent.program(), executable, &["update"])),
        UpdateSource::Cursor => install_spec(Agent::Cursor, home, facts),
        UpdateSource::Opencode(package) => match route {
            InstallRoute::HomebrewCask | InstallRoute::HomebrewFormula => {
                brew_spec(facts, &["upgrade", "opencode"])
            }
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, package, "latest", facts)
            }
            InstallRoute::Native | InstallRoute::Winget => {
                Ok(CommandSpec::new(agent.program(), executable, &["upgrade"]))
            }
        },
    }
}

async fn read_body(response: reqwest::Response) -> Option<String> {
    if !response.status().is_success() {
        return None;
    }
    let mut stream = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > MAX_HTTP_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).ok()
}

async fn newest_tag(web: &Client, releases: &str) -> Option<String> {
    let newest = web
        .head(releases)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut parts = newest.url().path_segments()?.rev();
    let tag = parts.next()?;
    (parts.next() == Some("tag")).then(|| tag.to_owned())
}

// A check, its cache entry and the command that applies it must agree on the
// release channel, including a change made outside Kodosi.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UpdateSource {
    Claude(&'static str),
    Codex,
    Copilot(CopilotSource),
    Antigravity,
    Cursor,
    Opencode(&'static str),
}

impl UpdateSource {
    fn for_program(
        agent: Agent,
        program: Option<&Path>,
        home: &Path,
        installed: Option<&str>,
    ) -> Self {
        let route = program.map_or(InstallRoute::Native, detect_route);
        Self::for_agent(agent, route, home, installed)
    }

    fn for_agent(agent: Agent, route: InstallRoute, home: &Path, installed: Option<&str>) -> Self {
        match agent {
            Agent::Claude => Self::Claude(claude_channel(home)),
            Agent::Codex => Self::Codex,
            Agent::Copilot => Self::Copilot(copilot_source(route, home, installed)),
            Agent::Antigravity => Self::Antigravity,
            Agent::Cursor => Self::Cursor,
            Agent::Opencode if major_of(installed) == Some(1) => Self::Opencode("opencode-ai"),
            Agent::Opencode => Self::Opencode("@opencode/cli"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CopilotSource {
    Stable,
    Prerelease,
    Package(&'static str),
}

fn copilot_source(route: InstallRoute, home: &Path, installed: Option<&str>) -> CopilotSource {
    let prerelease = copilot_prerelease(home, installed);
    match route {
        InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
            CopilotSource::Package(if prerelease { "prerelease" } else { "latest" })
        }
        _ if prerelease => CopilotSource::Prerelease,
        _ => CopilotSource::Stable,
    }
}

fn copilot_prerelease(home: &Path, installed: Option<&str>) -> bool {
    let config = home.join(".copilot").join("config.json");
    let channel = std::fs::read_to_string(config)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| {
            value
                .get("autoUpdatesChannel")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
    match channel.as_deref() {
        Some("stable") => false,
        Some("prerelease") => true,
        _ => installed
            .and_then(|version| Version::parse(version).ok())
            .is_some_and(|version| !version.pre.is_empty()),
    }
}

fn newest_copilot_prerelease(atom: &str, installed: Option<&str>) -> Option<String> {
    let current = installed.and_then(|version| Version::parse(version).ok());
    let mut best: Option<(Version, String)> = None;
    let marker = "/releases/tag/";
    let mut rest = atom;
    while let Some(pos) = rest.find(marker) {
        rest = &rest[pos + marker.len()..];
        let end = rest
            .find(|ch: char| matches!(ch, '"' | '\'' | '<' | '&' | ' ' | '\n' | '\r'))
            .unwrap_or(rest.len());
        let tag = &rest[..end];
        rest = &rest[end..];
        let Some(raw) = parse_version(Agent::Copilot, tag) else {
            continue;
        };
        let Ok(version) = Version::parse(&raw) else {
            continue;
        };
        // On the prerelease channel, never suggest replacing a prerelease build with the stable
        // release of the same major.minor.patch (e.g. 1.0.125-5 -> 1.0.125).
        let eligible = !version.pre.is_empty()
            || current.as_ref().is_some_and(|current| {
                (version.major, version.minor, version.patch)
                    > (current.major, current.minor, current.patch)
            });
        if !eligible {
            continue;
        }
        if best.as_ref().is_none_or(|(best_version, _)| {
            version.cmp_precedence(best_version) == Ordering::Greater
        }) {
            best = Some((version, raw));
        }
    }
    best.map(|(_, raw)| raw)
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

async fn npm_version(web: &Client, agent: Agent, package: &str, tag: &str) -> Option<String> {
    let url = format!("https://registry.npmjs.org/{package}/{tag}");
    let body = read_body(web.get(url).send().await.ok()?).await?;
    let json: serde_json::Value = serde_json::from_str(&body).ok()?;
    parse_version(agent, json.get("version")?.as_str()?)
}

async fn read_newest(
    web: &Client,
    source: UpdateSource,
    installed: Option<&str>,
) -> Option<String> {
    match source {
        UpdateSource::Claude(tag) => {
            let url = format!("https://downloads.claude.ai/claude-code-releases/{tag}");
            let body = read_body(web.get(url).send().await.ok()?).await?;
            parse_version(Agent::Claude, &body)
        }
        UpdateSource::Codex => {
            let tag = newest_tag(web, "https://github.com/openai/codex/releases/latest").await?;
            parse_version(Agent::Codex, &tag)
        }
        UpdateSource::Copilot(source) => match source {
            CopilotSource::Package(tag) => {
                npm_version(web, Agent::Copilot, "@github/copilot", tag).await
            }
            CopilotSource::Prerelease => {
                let body = read_body(
                    web.get("https://github.com/github/copilot-cli/releases.atom")
                        .send()
                        .await
                        .ok()?,
                )
                .await?;
                newest_copilot_prerelease(&body, installed)
            }
            CopilotSource::Stable => {
                let tag = newest_tag(web, "https://github.com/github/copilot-cli/releases/latest")
                    .await?;
                parse_version(Agent::Copilot, &tag)
            }
        },
        UpdateSource::Antigravity => {
            let platform = antigravity_platform()?;
            let url = format!(
                "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{platform}.json"
            );
            let body = read_body(web.get(url).send().await.ok()?).await?;
            let json: serde_json::Value = serde_json::from_str(&body).ok()?;
            parse_version(Agent::Antigravity, json.get("version")?.as_str()?)
        }
        UpdateSource::Cursor => {
            let body = read_body(web.get("https://cursor.com/install").send().await.ok()?).await?;
            find_cursor_stamp(&body)
        }
        UpdateSource::Opencode(package) => tokio::time::timeout(HTTP_TIMEOUT, async {
            let listed = tokio::time::timeout(
                Duration::from_secs(4),
                npm_version(web, Agent::Opencode, package, "latest"),
            )
            .await
            .ok()
            .flatten();
            if listed.is_some() {
                return listed;
            }
            let tag =
                newest_tag(web, "https://github.com/anomalyco/opencode/releases/latest").await?;
            parse_version(Agent::Opencode, &tag)
        })
        .await
        .ok()
        .flatten(),
    }
}

pub(super) fn major_of(version: Option<&str>) -> Option<u64> {
    Some(Version::parse(version?).ok()?.major)
}

#[derive(Default)]
struct TaskStore {
    revision: u64,
    tasks: HashMap<Agent, AgentTask>,
}

struct Failure {
    message: Text,
    typed: Option<String>,
}

struct Completed {
    command: String,
    previous: Option<String>,
}

impl From<Text> for Failure {
    fn from(message: Text) -> Self {
        Self {
            message,
            typed: None,
        }
    }
}

#[derive(Default)]
pub(super) struct AgentManager {
    tasks: Mutex<TaskStore>,
    tasks_watch: watch::Sender<u64>,
    answers: Mutex<HashMap<(Agent, &'static str), Answer>>,
    newest: Mutex<HashMap<Agent, Newest>>,
    web: OnceLock<Option<Client>>,
}

impl AgentManager {
    fn tasks(&self) -> MutexGuard<'_, TaskStore> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answers(&self) -> MutexGuard<'_, HashMap<(Agent, &'static str), Answer>> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn known_newest(&self) -> MutexGuard<'_, HashMap<Agent, Newest>> {
        self.newest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn web(&self) -> Option<&Client> {
        self.web
            .get_or_init(|| {
                Client::builder()
                    .timeout(HTTP_TIMEOUT)
                    .connect_timeout(Duration::from_secs(5))
                    .redirect(Policy::limited(5))
                    .user_agent(format!("Kodosi/{}", crate::PRODUCT_VERSION))
                    .build()
                    .ok()
            })
            .as_ref()
    }

    fn announce(&self, store: &mut TaskStore) {
        store.revision = store.revision.saturating_add(1);
        self.tasks_watch.send_replace(store.revision);
    }

    fn snapshot(&self) -> AgentTasksReply {
        let store = self.tasks();
        AgentTasksReply {
            revision: store.revision,
            tasks: Agent::ALL
                .into_iter()
                .filter_map(|agent| store.tasks.get(&agent).cloned())
                .collect(),
        }
    }

    fn lists(&self, status: AgentTaskStatus) -> bool {
        self.tasks()
            .tasks
            .values()
            .any(|task| task.status == status)
    }

    pub(super) fn works(&self) -> bool {
        self.lists(AgentTaskStatus::Running)
    }

    pub(super) async fn wait_tasks(&self, after: Option<u64>) -> AgentTasksReply {
        let mut rx = self.tasks_watch.subscribe();
        let current = *rx.borrow_and_update();
        if after == Some(current) {
            drop(tokio::time::timeout(TASK_WAIT, rx.changed()).await);
        }
        self.snapshot()
    }

    pub(super) async fn answer(
        &self,
        home: &Path,
        facts: &Facts,
        agent: Agent,
        argument: &'static str,
    ) -> Option<String> {
        let found = facts.executable(agent.program())?;
        let by = Program::of(&found, home, agent);
        if let Some(answer) = self.answers().get(&(agent, argument))
            && answer.by == by
            && ((agent != Agent::Copilot && answer.text.is_some())
                || answer.at.elapsed() < PROBE_RETRY)
        {
            return answer.text.clone();
        }
        // Settle and its catalog refresh inspect the same executable. Give
        // failed probes a short rest, invalidated by a replacement or an
        // explicit check just like successful answers.
        let text = models::run(facts, Some(&found), &[argument])
            .await
            .filter(|text| !text.trim().is_empty());
        self.answers().insert(
            (agent, argument),
            Answer {
                by,
                at: Instant::now(),
                text: text.clone(),
            },
        );
        text
    }

    pub(super) async fn installed_version(
        &self,
        home: &Path,
        facts: &Facts,
        agent: Agent,
    ) -> Option<String> {
        self.answer(home, facts, agent, "--version")
            .await
            .and_then(|text| parse_version(agent, &text))
    }

    async fn newest(
        &self,
        home: &Path,
        agent: Agent,
        installed: Option<&str>,
        program: Option<&Path>,
        asked: bool,
    ) -> Option<String> {
        let source = UpdateSource::for_program(agent, program, home, installed);
        if !asked
            && let Some(newest) = self.known_newest().get(&agent)
            && newest.applies(source)
            && newest.installed.as_deref() == installed
        {
            return newest.version.clone();
        }
        let version = read_newest(self.web()?, source, installed).await;
        self.known_newest().insert(
            agent,
            Newest {
                at: Instant::now(),
                source,
                installed: installed.map(str::to_owned),
                version: version.clone(),
            },
        );
        version
    }

    pub(super) async fn check_updates(
        &self,
        launcher: &Launcher,
        home: &Path,
        shell: &Path,
        asked: bool,
    ) -> AgentUpdatesReply {
        if asked {
            self.answers().clear();
        }
        let facts = &super::shell::facts(shell, asked).await;
        let checked = join_all(Agent::ALL.into_iter().map(|agent| async move {
            let program = facts.executable(agent.program());
            let installed = program.is_some() || facts.defines(agent.program());
            let installed_version = self.installed_version(home, facts, agent).await;
            let latest_version = if installed {
                self.newest(
                    home,
                    agent,
                    installed_version.as_deref(),
                    program.as_deref(),
                    asked,
                )
                .await
            } else {
                None
            };
            let update = AgentUpdateInfo {
                agent,
                update_available: matches!(
                    (&installed_version, &latest_version),
                    (Some(installed), Some(newest)) if is_newer(agent, installed, newest)
                ),
                installed_version,
                latest_version,
                can_update: program.is_some(),
            };
            (installed, update)
        }))
        .await;
        if asked {
            drop(launcher.refresh_catalog_from_facts(facts).await);
        }
        self.forget_resolved(&checked);
        AgentUpdatesReply {
            agents: checked.into_iter().map(|(_, update)| update).collect(),
        }
    }

    fn forget_resolved(&self, checked: &[(bool, AgentUpdateInfo)]) {
        let mut store = self.tasks();
        let listed = store.tasks.len();
        for (installed, update) in checked {
            let resolved = store.tasks.get(&update.agent).is_some_and(|task| {
                task.status == AgentTaskStatus::Failed
                    && match task.kind {
                        AgentTaskKind::Install => *installed && update.installed_version.is_some(),
                        AgentTaskKind::Update => {
                            update.installed_version.is_some()
                                && update.latest_version.is_some()
                                && !update.update_available
                        }
                    }
            });
            if resolved {
                store.tasks.remove(&update.agent);
            }
        }
        if store.tasks.len() != listed {
            self.announce(&mut store);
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
            let mut store = self.tasks();
            if store
                .tasks
                .get(&agent)
                .is_some_and(|task| task.status == AgentTaskStatus::Running)
            {
                drop(store);
                return self.snapshot();
            }
            store.tasks.insert(
                agent,
                AgentTask {
                    agent,
                    kind,
                    status: AgentTaskStatus::Running,
                    message: None,
                    command: None,
                },
            );
            self.announce(&mut store);
        }
        let manager = Arc::clone(self);
        let launcher = Arc::clone(launcher);
        tokio::spawn(async move {
            let outcome = match manager.run(&home, &shell, agent, kind).await {
                Ok(completed) => {
                    manager
                        .settle(&launcher, &home, &shell, agent, kind, completed)
                        .await
                }
                Err(failure) => Err(failure),
            };
            manager.finish(agent, kind, outcome.err());
        });
        self.snapshot()
    }

    async fn settle(
        &self,
        launcher: &Launcher,
        home: &Path,
        shell: &Path,
        agent: Agent,
        kind: AgentTaskKind,
        completed: Completed,
    ) -> Result<(), Failure> {
        self.answers().retain(|(of, _), _| *of != agent);
        let facts = super::shell::facts(shell, true).await;
        // A package manager can exit successfully with a placeholder or
        // leave the old executable first on PATH.
        let version = self.answer(home, &facts, agent, "--version").await;
        drop(launcher.refresh_catalog_from_facts(&facts).await);
        let installed = match (version, completed.previous) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(version), Some(previous)) => {
                let now = parse_version(agent, &version);
                if now.as_ref() == Some(&previous) {
                    // Another updater can install the release shown in Machines
                    // before we start. Only accept that exact target and channel.
                    let program = facts.executable(agent.program());
                    let source =
                        UpdateSource::for_program(agent, program.as_deref(), home, Some(&previous));
                    self.known_newest()
                        .get(&agent)
                        .is_some_and(|release| release.applies(source) && release.version == now)
                } else {
                    now.is_some_and(|now| is_newer(agent, &previous, &now))
                }
            }
        };
        if installed {
            return Ok(());
        }
        let message =
            if kind == AgentTaskKind::Install && facts.executable(agent.program()).is_none() {
                installed_not_on_path_note(agent, home)
            } else {
                failure_text(agent, kind)
            };
        Err(Failure {
            message,
            typed: Some(completed.command),
        })
    }

    fn finish(&self, agent: Agent, kind: AgentTaskKind, failure: Option<Failure>) {
        let (status, message, command) = match failure {
            Some(failure) => (
                AgentTaskStatus::Failed,
                Some(failure.message),
                failure.typed,
            ),
            None => (AgentTaskStatus::Done, None, None),
        };
        let mut store = self.tasks();
        store.tasks.insert(
            agent,
            AgentTask {
                agent,
                kind,
                status,
                message,
                command,
            },
        );
        self.announce(&mut store);
    }

    async fn run(
        &self,
        home: &Path,
        shell: &Path,
        agent: Agent,
        kind: AgentTaskKind,
    ) -> Result<Completed, Failure> {
        let facts = super::shell::facts(shell, true).await;
        let (mut spec, previous) = match kind {
            AgentTaskKind::Install => (install_spec(agent, home, &facts)?, None),
            AgentTaskKind::Update => {
                let program = facts.executable(agent.program()).ok_or_else(|| {
                    text!(
                        "{agent} is not installed on this computer.",
                        agent = agent.label()
                    )
                })?;
                let installed = self.installed_version(home, &facts, agent).await;
                let spec = update_spec(agent, home, &facts, &program, installed.as_deref())?;
                (spec, installed)
            }
        };
        spec.prepare(&facts, agent).await?;
        let mut command = tokio::process::Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(home)
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("NONINTERACTIVE", "1")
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
        let ended = tokio::time::timeout(TASK_TIMEOUT, async {
            tokio::join!(read_tail(stdout), read_tail(stderr), child.wait())
        })
        .await;
        let Ok((out, err, status)) = ended else {
            if let Some(group) = &group {
                group.end(true);
            }
            drop(child.start_kill());
            tracing::warn!(agent = agent.name(), ?kind, "agent task timed out");
            return Err(Failure {
                message: match kind {
                    AgentTaskKind::Install => {
                        text!("Installing {agent} took too long.", agent = agent.label())
                    }
                    AgentTaskKind::Update => {
                        text!("Updating {agent} took too long.", agent = agent.label())
                    }
                },
                typed: Some(spec.typed),
            });
        };
        match status {
            Ok(status) if status.success() => Ok(Completed {
                command: spec.typed,
                previous,
            }),
            Ok(status) => {
                let err = String::from_utf8_lossy(&err);
                let out = String::from_utf8_lossy(&out);
                tracing::warn!(
                    agent = agent.name(),
                    ?kind,
                    code = ?status.code(),
                    stderr = %err.trim(),
                    stdout = %out.trim(),
                    "agent task failed"
                );
                Err(failure(agent, kind, &err, &out, spec.typed))
            }
            Err(error) => {
                tracing::warn!(%error, agent = agent.name(), ?kind, "agent task wait failed");
                Err(failure_text(agent, kind).into())
            }
        }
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

async fn read_tail(stream: Option<impl tokio::io::AsyncRead + Unpin>) -> Vec<u8> {
    let mut tail = Vec::new();
    if let Some(mut stream) = stream {
        let mut chunk = [0_u8; 4096];
        while let Ok(count) = stream.read(&mut chunk).await {
            if count == 0 {
                break;
            }
            append_tail(&mut tail, &chunk[..count], MAX_OUTPUT_BYTES);
        }
    }
    tail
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

fn failure(agent: Agent, kind: AgentTaskKind, err: &str, out: &str, typed: String) -> Failure {
    if err.contains("ESTRICTALLOWSCRIPTS") {
        return setup::blocked("npm", agent).into();
    }
    let all = format!("{err}\n{out}").to_ascii_lowercase();
    let words: Vec<&str> = all
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .collect();
    let names = |phrases: &[&str], whole: &[&str]| {
        phrases.iter().any(|phrase| all.contains(phrase))
            || whole.iter().any(|word| words.contains(word))
    };
    let message = if names(
        &[
            "permission denied",
            "operation not permitted",
            "requires elevation",
        ],
        &["eacces", "sudo"],
    ) {
        text!(
            "This computer did not allow changing {agent}.",
            agent = agent.label()
        )
    } else if names(
        &[
            "could not resolve host",
            "failed to connect",
            "network is unreachable",
            "timed out",
        ],
        &["dns"],
    ) {
        return text!(
            "Could not reach the download server for {agent}.",
            agent = agent.label()
        )
        .into();
    } else {
        match (said(err, out), kind) {
            (Some(said), AgentTaskKind::Install) => text!(
                "{agent} could not be installed: {said}",
                agent = agent.label(),
                said = said
            ),
            (Some(said), AgentTaskKind::Update) => text!(
                "{agent} could not be updated: {said}",
                agent = agent.label(),
                said = said
            ),
            (None, _) => failure_text(agent, kind),
        }
    };
    Failure {
        message,
        typed: Some(typed),
    }
}

fn said(err: &str, out: &str) -> Option<String> {
    let lines = |text: &str| -> Vec<String> {
        text.lines()
            .map(shown)
            .filter(|line| !line.is_empty())
            .collect()
    };
    let (err, out) = (lines(err), lines(out));
    let names_a_failure = |line: &&String| {
        let line = line.to_ascii_lowercase();
        NAMES_A_FAILURE.iter().any(|word| line.contains(word))
    };
    [&err, &out]
        .into_iter()
        .find_map(|lines| lines.iter().rev().find(names_a_failure))
        .or_else(|| err.last())
        .or_else(|| out.last())
        .cloned()
}

fn shown(line: &str) -> String {
    let last = line
        .split('\r')
        .rfind(|part| !part.trim().is_empty())
        .unwrap_or_default();
    let plain: String = without_escapes(last)
        .chars()
        .filter(|letter| !letter.is_control())
        .collect();
    let plain = plain.trim();
    if plain.len() > MOST_SAID {
        format!("{}…", &plain[..plain.floor_char_boundary(MOST_SAID)])
    } else {
        plain.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn an_update_requires_a_working_launcher_and_a_newer_version() {
        let home = tempfile::tempdir().unwrap();
        let root = kodosi_os::fs::canonicalize(home.path()).unwrap();
        let bin = root.join("node_modules");
        std::fs::create_dir(&bin).unwrap();
        let shell = root.join("sh");
        let write = kodosi_os::process::write_program;
        write(
            &shell,
            &format!(
                "#!/bin/sh\nprintf '\\036kodosi-agents\\npath\\t%s\\n\\036end\\n' '{}'\n",
                bin.display()
            ),
        )
        .unwrap();
        for agent in Agent::ALL {
            write(&bin.join(agent.program()), "#!/bin/sh\necho 1.0.0\n").unwrap();
        }
        // Like a package with its postinstall skipped, the new file exists but cannot start.
        write(
            &bin.join("npm"),
            r#"#!/bin/sh
if [ "$1" = config ]; then
    printf 'ignore-scripts=false\nallow-scripts=\nstrict-allow-scripts=false\n'
    exit 0
fi
printf '%s' "$*" > invocation
if [ ! -f attempted ]; then
    : > attempted
elif [ -f retry ]; then
    printf '#!/bin/sh\necho 2.0.0\n' > node_modules/claude
else
    printf '#!/bin/sh\nif [ "$1" = --version ]; then printf x >> "$0.calls"; fi\nexit 126\n' > node_modules/claude
fi
"#,
        )
        .unwrap();
        let launcher = Arc::new(Launcher::load(&root, &root, &shell));
        for (attempt, expected) in [
            AgentTaskStatus::Failed,
            AgentTaskStatus::Failed,
            AgentTaskStatus::Done,
        ]
        .into_iter()
        .enumerate()
        {
            let mut state = launcher.update_agent(Agent::Claude);
            while state.tasks[0].status == AgentTaskStatus::Running {
                state = launcher.agent_tasks(Some(state.revision)).await;
            }
            assert_eq!(state.tasks[0].status, expected);
            let args = std::fs::read_to_string(root.join("invocation")).unwrap();
            assert_eq!(
                args,
                "install -g @anthropic-ai/claude-code@latest --allow-scripts=@anthropic-ai/claude-code"
            );
            if expected == AgentTaskStatus::Failed {
                assert_eq!(
                    state.tasks[0].command.as_deref(),
                    Some(format!("npm {args}").as_str())
                );
            }
            if attempt == 1 {
                assert_eq!(std::fs::read(bin.join("claude.calls")).unwrap(), b"x");
                std::fs::write(root.join("retry"), b"").unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn packaged_claude_keeps_the_channel_checked_in_machines() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let config = root.join(".claude");
        std::fs::create_dir(&config).unwrap();
        std::fs::write(
            config.join("settings.json"),
            r#"{"autoUpdatesChannel":"stable"}"#,
        )
        .unwrap();
        let facts = Facts {
            path: Some(root.as_os_str().to_owned()),
            ..Facts::default()
        };
        for (bin, dir) in [("npm", "node_modules"), ("pnpm", ".pnpm"), ("bun", ".bun")] {
            std::os::unix::fs::symlink(std::env::current_exe().unwrap(), root.join(bin)).unwrap();
            let spec = update_spec(
                Agent::Claude,
                root,
                &facts,
                &root.join(dir).join("claude"),
                Some("2.1.311"),
            )
            .unwrap();
            assert!(
                spec.args
                    .contains(&OsString::from("@anthropic-ai/claude-code@stable")),
                "{}",
                spec.typed
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn copilot_package_checks_follow_the_tag_the_installer_will_use() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path();
        let config = base.join(".copilot");
        std::fs::create_dir(&config).unwrap();
        let facts = Facts {
            path: Some(base.as_os_str().to_owned()),
            ..Facts::default()
        };
        for (bin, relative) in [("npm", "node_modules"), ("pnpm", ".pnpm"), ("bun", ".bun")] {
            std::os::unix::fs::symlink(std::env::current_exe().unwrap(), base.join(bin)).unwrap();
            let program = base.join(relative).join("copilot");
            for (channel, expected) in [("prerelease", "prerelease"), ("stable", "latest")] {
                std::fs::write(
                    config.join("config.json"),
                    format!(r#"{{"autoUpdatesChannel":"{channel}"}}"#),
                )
                .unwrap();
                let installed = Some("1.0.125-5");
                let source = copilot_source(detect_route(&program), base, installed);
                let CopilotSource::Package(tag) = source else {
                    panic!("expected a registry check")
                };
                assert_eq!(tag, expected);
                let update =
                    update_spec(Agent::Copilot, base, &facts, &program, installed).unwrap();
                assert_eq!(
                    update.args.last().unwrap(),
                    &OsString::from(format!("@github/copilot@{tag}"))
                );
            }
        }
    }

    #[test]
    fn copilot_prerelease_tracks_prereleases_without_offering_stable_downgrade() {
        let home = tempfile::tempdir().unwrap();
        assert!(copilot_prerelease(home.path(), Some("1.0.125-5")));
        assert!(!copilot_prerelease(home.path(), Some("1.0.125")));

        let atom_before_next_pre = r#"
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125"/>
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125-5"/>
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125-4"/>
        "#;
        let newest = newest_copilot_prerelease(atom_before_next_pre, Some("1.0.125-5")).unwrap();
        assert_eq!(newest, "1.0.125-5");
        assert!(!is_newer(Agent::Copilot, "1.0.125-5", &newest));

        let atom_with_next_pre = r#"
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.126-0"/>
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125"/>
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125-5"/>
        "#;
        let newest = newest_copilot_prerelease(atom_with_next_pre, Some("1.0.125-5")).unwrap();
        assert_eq!(newest, "1.0.126-0");
        assert!(is_newer(Agent::Copilot, "1.0.125-5", &newest));
        assert!(!is_newer(Agent::Copilot, "1.0.126-0", &newest));

        let copilot_dir = home.path().join(".copilot");
        std::fs::create_dir_all(&copilot_dir).unwrap();
        std::fs::write(
            copilot_dir.join("config.json"),
            r#"{"autoUpdatesChannel":"stable"}"#,
        )
        .unwrap();
        assert!(!copilot_prerelease(home.path(), Some("1.0.125-5")));

        std::fs::write(
            copilot_dir.join("config.json"),
            r#"{"autoUpdatesChannel":"prerelease"}"#,
        )
        .unwrap();
        assert!(copilot_prerelease(home.path(), Some("1.0.125")));
    }
}
