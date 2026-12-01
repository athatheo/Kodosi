use std::{
    collections::HashMap,
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};

use futures_util::{StreamExt as _, stream};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    process::{Child, ChildStdin, ChildStdout},
};

use super::{
    AccountUsage, Agent, AgentAccount, AgentCatalog, AgentUsageReply, Runner, UsageLevel,
    UsageLimit, models::CLAUDE_MODELS,
};

const READING_LIFE: Duration = Duration::from_secs(60);
const READS_AT_ONCE: usize = 3;
const READ_TIME: Duration = Duration::from_secs(20);
const END_GRACE: Duration = Duration::from_secs(2);
const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_HEADER: u64 = 1024;
const MAX_SCOPE_CHARS: usize = 32;
const NEAR: u8 = 80;
const SESSION_HOURS: u32 = 5;
const WEEK_HOURS: u32 = 7 * 24;

pub(super) const fn reports(agent: Agent) -> bool {
    matches!(
        agent,
        Agent::Claude | Agent::Codex | Agent::Copilot | Agent::Antigravity
    )
}

/// The limits that a group of models shares, with the names of its models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UsageGroup {
    pub(crate) models: Vec<String>,
    pub(crate) limits: Vec<UsageLimit>,
}

#[derive(Default)]
pub(super) struct Readings(tokio::sync::Mutex<HashMap<(Agent, AgentAccount), Reading>>);

struct Reading {
    tried: Instant,
    usage: Option<AccountUsage>,
}

impl Readings {
    pub(super) async fn refresh(
        &self,
        catalog: &AgentCatalog,
        shell: &Path,
        home: &Path,
    ) -> AgentUsageReply {
        let mut readings = self.0.lock().await;
        let accounts = catalog
            .agents
            .iter()
            .filter(|info| info.installed && info.reports_usage)
            .flat_map(|info| {
                // Antigravity CLI keeps one sign-in and reports its own state of it.
                info.accounts
                    .iter()
                    .filter(|account| account.identity.is_some() || info.agent.home().is_none())
                    .map(|account| (info.agent, account.clone()))
            })
            .collect::<Vec<_>>();
        let stale = accounts
            .iter()
            .filter(|key| {
                readings
                    .get(*key)
                    .is_none_or(|reading| reading.tried.elapsed() >= READING_LIFE)
            })
            .cloned()
            .collect::<Vec<_>>();
        let read = stream::iter(stale)
            .map(|(agent, account)| async move {
                let limits = read_account(agent, &account, shell, home).await;
                (agent, account, limits)
            })
            .buffer_unordered(READS_AT_ONCE)
            .collect::<Vec<_>>()
            .await;
        for (agent, account, limits) in read {
            let usage = match limits {
                Ok(limits) => Some(AccountUsage {
                    agent,
                    account: account.name.clone(),
                    limits,
                    read_at_ms: crate::identity::now_ms(),
                }),
                Err(error) => {
                    tracing::warn!(%error, agent = agent.name(), "plan usage not read; the last reading stays");
                    readings
                        .get(&(agent, account.clone()))
                        .and_then(|reading| reading.usage.clone())
                }
            };
            readings.insert(
                (agent, account),
                Reading {
                    tried: Instant::now(),
                    usage,
                },
            );
        }
        readings.retain(|key, _| accounts.contains(key));
        let accounts = accounts
            .iter()
            .filter_map(|key| readings.get(key)?.usage.clone())
            .filter(|usage| !usage.limits.is_empty())
            .collect();
        drop(readings);
        AgentUsageReply { accounts }
    }
}

async fn read_account(
    agent: Agent,
    account: &AgentAccount,
    shell: &Path,
    home: &Path,
) -> Result<Vec<UsageLimit>, String> {
    let runner = super::runner(shell, home, agent, account)
        .await
        .ok_or_else(|| format!("{} is not installed.", agent.label()))?;
    read(agent, &runner, home).await
}

async fn read(agent: Agent, runner: &Runner, home: &Path) -> Result<Vec<UsageLimit>, String> {
    let mut process = Process::start(agent, runner, home)?;
    let limits = tokio::time::timeout(READ_TIME, process.ask(agent))
        .await
        .map_err(|_| format!("{} did not report its usage in time.", agent.label()))??;
    process.finish().await;
    Ok(upcoming(limits, crate::identity::now_ms()))
}

struct Process {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Process {
    fn start(agent: Agent, runner: &Runner, home: &Path) -> Result<Self, String> {
        let arguments: &[&str] = match agent {
            Agent::Claude => &[
                "--safe-mode",
                "-p",
                "/usage",
                "--output-format",
                "stream-json",
                "--verbose",
                "--no-session-persistence",
            ],
            Agent::Codex => &["app-server"],
            Agent::Copilot => &["--server", "--stdio", "--no-auto-update"],
            Agent::Antigravity => &["-p", "/usage", "--output-format", "json"],
            Agent::Cursor | Agent::Opencode => {
                return Err(format!("{} reports no plan usage.", agent.label()));
            }
        };
        let mut command = tokio::process::Command::new(&runner.program);
        command
            .args(arguments)
            .current_dir(home)
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("COPILOT_AUTO_UPDATE", "false")
            .stdin(if matches!(agent, Agent::Claude | Agent::Antigravity) {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(path) = &runner.path {
            command.env("PATH", path);
        }
        if let Some((_, variable)) = agent.home() {
            command.env_remove(variable);
        }
        for (name, value) in &runner.variables {
            command.env(name, value);
        }
        kodosi_os::process::without_terminal(command.as_std_mut());
        let mut child = command
            .spawn()
            .map_err(|error| format!("{} did not start: {error}", agent.label()))?;
        let output = child
            .stdout
            .take()
            .map(BufReader::new)
            .ok_or_else(|| format!("{} gave no output.", agent.label()))?;
        Ok(Self {
            input: child.stdin.take(),
            child,
            output,
        })
    }

    async fn finish(mut self) {
        drop(self.input.take());
        drop(tokio::time::timeout(END_GRACE, self.child.wait()).await);
    }

    async fn ask(&mut self, agent: Agent) -> Result<Vec<UsageLimit>, String> {
        match agent {
            Agent::Claude => self.claude().await,
            Agent::Codex => self.codex().await,
            Agent::Copilot => self.copilot().await,
            Agent::Antigravity => self.antigravity().await,
            Agent::Cursor | Agent::Opencode => Ok(Vec::new()),
        }
    }

    async fn claude(&mut self) -> Result<Vec<UsageLimit>, String> {
        while let Some(message) = self.line().await? {
            if let Some(report) = message.get("usage_report") {
                return Ok(claude(report));
            }
            if message.get("type").and_then(Value::as_str) == Some("result") {
                return Ok(Vec::new());
            }
        }
        Err(ended(Agent::Claude))
    }

    async fn codex(&mut self) -> Result<Vec<UsageLimit>, String> {
        self.send_line(&json!({
            "method": "initialize",
            "id": 0,
            "params": {"clientInfo": {"name": "kodosi", "title": "Kodosi", "version": env!("CARGO_PKG_VERSION")}},
        }))
        .await?;
        self.line_answer(0).await?;
        self.send_line(&json!({"method": "initialized"})).await?;
        self.send_line(&json!({"method": "account/rateLimits/read", "id": 1}))
            .await?;
        Ok(codex(&self.line_answer(1).await?))
    }

    async fn copilot(&mut self) -> Result<Vec<UsageLimit>, String> {
        self.send_frame(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "account.getQuota", "params": {}}),
        )
        .await?;
        loop {
            let message = self.frame().await?.ok_or_else(|| ended(Agent::Copilot))?;
            if let Some(result) = answer(&message, 1)? {
                return Ok(copilot(&result));
            }
        }
    }

    async fn antigravity(&mut self) -> Result<Vec<UsageLimit>, String> {
        let result = self
            .line()
            .await?
            .ok_or_else(|| ended(Agent::Antigravity))?;
        Ok(antigravity_plan(&result, crate::identity::now_ms())
            .into_iter()
            .flat_map(|group| group.limits)
            .collect())
    }

    async fn line_answer(&mut self, id: u64) -> Result<Value, String> {
        loop {
            let message = self.line().await?.ok_or_else(|| ended(Agent::Codex))?;
            if let Some(result) = answer(&message, id)? {
                return Ok(result);
            }
        }
    }

    async fn line(&mut self) -> Result<Option<Value>, String> {
        loop {
            let mut bytes = Vec::new();
            let read = (&mut self.output)
                .take(MAX_MESSAGE as u64 + 1)
                .read_until(b'\n', &mut bytes)
                .await
                .map_err(|error| error.to_string())?;
            if read == 0 {
                return Ok(None);
            }
            if bytes.len() > MAX_MESSAGE {
                return Err("The agent sent a message that is too long.".to_owned());
            }
            if let Ok(value) = serde_json::from_slice(&bytes) {
                return Ok(Some(value));
            }
        }
    }

    async fn frame(&mut self) -> Result<Option<Value>, String> {
        let mut length = None;
        loop {
            let mut header = Vec::new();
            let read = (&mut self.output)
                .take(MAX_HEADER)
                .read_until(b'\n', &mut header)
                .await
                .map_err(|error| error.to_string())?;
            if read == 0 {
                return Ok(None);
            }
            let header = String::from_utf8_lossy(&header);
            let header = header.trim();
            if header.is_empty() {
                if length.is_some() {
                    break;
                }
                continue;
            }
            if let Some((name, value)) = header.split_once(':')
                && name.trim().eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse::<usize>().ok();
            }
        }
        let length = length
            .filter(|length| *length <= MAX_MESSAGE)
            .ok_or_else(|| "The agent sent a message that is too long.".to_owned())?;
        let mut body = vec![0; length];
        self.output
            .read_exact(&mut body)
            .await
            .map_err(|error| error.to_string())?;
        Ok(Some(serde_json::from_slice(&body).unwrap_or_default()))
    }

    async fn send_line(&mut self, message: &Value) -> Result<(), String> {
        self.send(format!("{message}\n").as_bytes()).await
    }

    async fn send_frame(&mut self, message: &Value) -> Result<(), String> {
        let body = message.to_string();
        self.send(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
            .await
    }

    async fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let input = self
            .input
            .as_mut()
            .ok_or_else(|| "The agent takes no input.".to_owned())?;
        input
            .write_all(bytes)
            .await
            .map_err(|error| error.to_string())?;
        input.flush().await.map_err(|error| error.to_string())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let (Some(pid), Ok(None)) = (self.child.id(), self.child.try_wait()) {
            kodosi_os::process::end_group(pid, true);
        }
    }
}

fn ended(agent: Agent) -> String {
    format!("{} ended without its usage.", agent.label())
}

fn answer(message: &Value, id: u64) -> Result<Option<Value>, String> {
    if message.get("method").is_some() || message.get("id").and_then(Value::as_u64) != Some(id) {
        return Ok(None);
    }
    if let Some(error) = message.get("error") {
        return Err(error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("The agent refused the usage request.")
            .to_owned());
    }
    Ok(Some(message.get("result").cloned().unwrap_or_default()))
}

fn claude(report: &Value) -> Vec<UsageLimit> {
    report
        .pointer("/rate_limits/limits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
            let hours = match (text("kind"), text("group")) {
                ("session", _) | (_, "session") => Some(SESSION_HOURS),
                (_, "weekly") => Some(WEEK_HOURS),
                (_, "monthly") => None,
                _ => return None,
            };
            let (scope, model) = match row.get("scope").filter(|scope| !scope.is_null()) {
                None => (None, None),
                Some(scope) => {
                    let name = |pointer: &str| {
                        scope
                            .pointer(pointer)
                            .and_then(Value::as_str)
                            .and_then(scope_name)
                    };
                    match name("/model/display_name") {
                        Some(model) => (Some(model.clone()), Some(claude_model(model))),
                        None => (Some(name("/surface/display_name")?), None),
                    }
                }
            };
            Some(UsageLimit {
                scope,
                model,
                resets_at_ms: rfc3339_ms(text("resets_at")),
                ..limit(
                    hours,
                    row.get("percent")?.as_f64()?,
                    matches!(text("severity"), "warning" | "critical"),
                    false,
                )?
            })
        })
        .collect()
}

/// Parses the rate-limit windows reported live by a running Claude Code session.
pub(crate) fn claude_limits(windows: &Value) -> Vec<UsageLimit> {
    let limits = windows
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|window| {
            let hours = match window.get("kind")?.as_str()? {
                "five_hour" => SESSION_HOURS,
                "seven_day" => WEEK_HOURS,
                _ => return None,
            };
            Some(UsageLimit {
                resets_at_ms: window
                    .get("resetsAt")
                    .and_then(Value::as_str)
                    .and_then(rfc3339_ms),
                ..limit(
                    Some(hours),
                    window.get("percentUsed")?.as_f64()?,
                    false,
                    false,
                )?
            })
        })
        .collect();
    upcoming(limits, crate::identity::now_ms())
}

/// Parses Codex `rateLimits` snapshots from both account polling and live `app-server` events.
pub(crate) fn codex(result: &Value) -> Vec<UsageLimit> {
    let Some(snapshot) = result.get("rateLimits") else {
        return Vec::new();
    };
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|window| {
            let window = snapshot.get(window)?;
            let minutes = window.get("windowDurationMins")?.as_u64()?;
            let hours = u32::try_from(minutes.div_ceil(60)).ok()?;
            Some(UsageLimit {
                resets_at_ms: window
                    .get("resetsAt")
                    .and_then(Value::as_u64)
                    .and_then(|seconds| seconds.checked_mul(1000)),
                ..limit(
                    Some(hours),
                    window.get("usedPercent")?.as_f64()?,
                    false,
                    false,
                )?
            })
        })
        .collect()
}

fn copilot(result: &Value) -> Vec<UsageLimit> {
    result
        .pointer("/quotaSnapshots/premium_interactions")
        .map_or_default(|quota| {
            let resets_at_ms = quota
                .get("resetDate")
                .and_then(Value::as_str)
                .and_then(rfc3339_ms);
            copilot_plan(quota, resets_at_ms)
        })
}

/// Parses the plan quota reported live by a running Copilot CLI session.
pub(crate) fn copilot_limits(quota: &Value) -> Vec<UsageLimit> {
    let resets_at_ms = quota.get("resetDateEpochMs").and_then(Value::as_u64);
    upcoming(copilot_plan(quota, resets_at_ms), crate::identity::now_ms())
}

fn copilot_plan(quota: &Value, resets_at_ms: Option<u64>) -> Vec<UsageLimit> {
    let flag = |key: &str| quota.get(key).and_then(Value::as_bool) == Some(true);
    if flag("isUnlimitedEntitlement") {
        return Vec::new();
    }
    quota
        .get("remainingPercentage")
        .and_then(Value::as_f64)
        .and_then(|remaining| {
            limit(
                None,
                100.0 - remaining,
                false,
                flag("usageAllowedWithExhaustedQuota"),
            )
        })
        .map(|limit| UsageLimit {
            resets_at_ms,
            ..limit
        })
        .into_iter()
        .collect()
}

/// Parses the plan of `agy -p /usage --output-format json`: a weekly and a five-hour limit for
/// each group of models, which names its models in its description.
pub(crate) fn antigravity_plan(result: &Value, now_ms: u64) -> Vec<UsageGroup> {
    result
        .pointer("/command/data/groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|group| {
            let scope = group
                .get("name")
                .and_then(Value::as_str)
                .and_then(scope_name);
            let limits = group
                .get("buckets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|bucket| bucket.get("disabled").and_then(Value::as_bool) != Some(true))
                .filter_map(|bucket| {
                    let hours = match bucket.get("window")?.as_str()? {
                        "5h" => SESSION_HOURS,
                        "weekly" => WEEK_HOURS,
                        _ => return None,
                    };
                    let left = bucket.get("remaining_fraction")?.as_f64()?;
                    Some(UsageLimit {
                        scope: scope.clone(),
                        resets_at_ms: bucket
                            .get("reset_time")
                            .and_then(Value::as_str)
                            .and_then(rfc3339_ms),
                        ..limit(Some(hours), (1.0 - left) * 100.0, false, false)?
                    })
                })
                .collect::<Vec<_>>();
            let models = group
                .get("description")
                .and_then(Value::as_str)
                .and_then(|description| description.split_once(':'))
                .map_or_default(|(_, models)| {
                    models
                        .split(',')
                        .map(str::trim)
                        .filter(|model| !model.is_empty())
                        .map(str::to_owned)
                        .collect()
                });
            (!limits.is_empty()).then(|| UsageGroup {
                models,
                limits: upcoming(limits, now_ms),
            })
        })
        .collect()
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the percentage is rounded and clamped to 0 through 100 first"
)]
fn limit(hours: Option<u32>, percent: f64, warned: bool, continues: bool) -> Option<UsageLimit> {
    if !percent.is_finite() || hours == Some(0) {
        return None;
    }
    let used = percent.round().clamp(0.0, 100.0) as u8;
    let level = if used >= 100 && !continues {
        UsageLevel::Reached
    } else if warned || used >= NEAR {
        UsageLevel::Near
    } else {
        UsageLevel::Normal
    };
    Some(UsageLimit {
        hours,
        scope: None,
        model: None,
        used,
        level,
        resets_at_ms: None,
    })
}

fn claude_model(name: String) -> String {
    let model = name
        .split(|letter: char| !letter.is_alphanumeric())
        .find_map(|word| {
            CLAUDE_MODELS
                .iter()
                .find(|(_, label)| label.eq_ignore_ascii_case(word))
        });
    model.map_or(name, |(id, _)| (*id).to_owned())
}

fn rfc3339_ms(text: &str) -> Option<u64> {
    let moment =
        time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()?;
    u64::try_from(moment.unix_timestamp_nanos() / 1_000_000).ok()
}

fn scope_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()
        && name.chars().count() <= MAX_SCOPE_CHARS
        && !name.chars().any(char::is_control))
    .then(|| name.to_owned())
}

fn upcoming(mut limits: Vec<UsageLimit>, now_ms: u64) -> Vec<UsageLimit> {
    let life = u64::try_from(READING_LIFE.as_millis()).unwrap_or(u64::MAX);
    for limit in &mut limits {
        limit.resets_at_ms = limit
            .resets_at_ms
            .filter(|resets| *resets > now_ms.saturating_add(life));
    }
    limits
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
