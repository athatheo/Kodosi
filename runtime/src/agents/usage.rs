use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

use futures_util::{StreamExt as _, stream};
use serde_json::{Value, json};

use super::{
    AccountUsage, Agent, AgentAccount, AgentCatalog, AgentInfo, AgentUsageReply, Runner,
    UsageLevel, UsageLimit,
    models::claude_alias,
    server::{self, COPILOT_SERVER, Process},
};

const READING_LIFE: Duration = Duration::from_secs(60);
const READS_AT_ONCE: usize = 3;
const READ_TIME: Duration = Duration::from_secs(20);
const MAX_SCOPE_CHARS: usize = 32;
const MAX_ACCOUNT_CHARS: usize = 256;
const NEAR: u8 = 80;
const SESSION_MINUTES: u32 = 5 * 60;
const WEEK_MINUTES: u32 = 7 * 24 * 60;

pub(super) const fn reports(agent: Agent) -> bool {
    matches!(
        agent,
        Agent::Claude | Agent::Codex | Agent::Copilot | Agent::Antigravity
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UsageGroup {
    models: Vec<String>,
    limits: Vec<UsageLimit>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct GroupedPlan {
    read_at_ms: u64,
    groups: Vec<UsageGroup>,
}

impl GroupedPlan {
    pub(crate) fn for_model(&self, name: &str, now_ms: u64) -> Vec<UsageLimit> {
        self.groups
            .iter()
            .find(|group| group.models.iter().any(|model| model == name))
            .into_iter()
            .flat_map(|group| &group.limits)
            .filter(|limit| limit.active_at(now_ms))
            .cloned()
            .collect()
    }

    pub(crate) fn reading(&self) -> PlanReading {
        PlanReading {
            agent: Agent::Antigravity,
            account: None,
            read_at_ms: self.read_at_ms,
            limits: self
                .groups
                .iter()
                .flat_map(|group| group.limits.iter().cloned())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanReading {
    pub(crate) agent: Agent,
    pub(crate) account: Option<String>,
    pub(crate) read_at_ms: u64,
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
        reported: &[PlanReading],
    ) -> AgentUsageReply {
        let mut readings = self.0.lock().await;
        let mut accounts = Vec::new();
        let mut shown = Vec::new();
        for info in catalog
            .agents
            .iter()
            .filter(|info| info.installed && info.reports_usage)
        {
            if info.agent == Agent::Antigravity {
                let now = crate::identity::now_ms();
                if let Some(usage) = shown_by_sessions(info, reported, now)
                    && Duration::from_millis(now.saturating_sub(usage.read_at_ms)) < READING_LIFE
                {
                    shown.push(usage);
                } else if let Some(account) = antigravity_account(info, shell).await {
                    accounts.push((info.agent, account));
                }
                continue;
            }
            accounts.extend(
                info.accounts
                    .iter()
                    .filter(|account| account.identity.is_some())
                    .map(|account| (info.agent, account.clone())),
            );
        }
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
        let now = crate::identity::now_ms();
        shown.extend(
            accounts
                .iter()
                .filter_map(|key| readings.get(key)?.usage.clone())
                .filter_map(|usage| current(usage, now)),
        );
        AgentUsageReply { accounts: shown }
    }
}

async fn antigravity_account(info: &AgentInfo, shell: &Path) -> Option<AgentAccount> {
    let mut account = info.accounts.first()?.clone();
    let facts = super::shell::facts(shell, false).await;
    let program = facts.executable(info.agent.program())?;
    // Only --status is safe before sign-in. Its output keys the private cache,
    // never the account name sent to a viewer.
    let status = super::models::run(&facts, Some(&program), &["login", "--status"]).await?;
    let status = status.trim();
    if status.is_empty() || status.len() > MAX_ACCOUNT_CHARS {
        return None;
    }
    account.identity = Some(status.to_owned());
    Some(account)
}

fn shown_by_sessions(info: &AgentInfo, reported: &[PlanReading], now: u64) -> Option<AccountUsage> {
    let readings = reported
        .iter()
        .filter(|reading| reading.agent == info.agent);
    let mut named = readings
        .clone()
        .filter_map(|reading| reading.account.as_deref());
    let account = named.next();
    if let Some(first) = account
        && named.any(|other| other != first)
    {
        return None;
    }
    let reading = readings
        .filter(|reading| reading.account.as_deref() == account)
        .max_by_key(|reading| reading.read_at_ms)?;
    let account = info.accounts.first()?.name.clone();
    current(
        AccountUsage {
            agent: info.agent,
            account,
            limits: reading.limits.clone(),
            read_at_ms: reading.read_at_ms,
        },
        now,
    )
}

// A failed refresh can leave a good reading in the cache. Expire only
// the windows that have reset, including during the cache's last minute.
fn current(mut usage: AccountUsage, now_ms: u64) -> Option<AccountUsage> {
    usage.limits.retain(|limit| limit.active_at(now_ms));
    (!usage.limits.is_empty()).then_some(usage)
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
    let mut process = Process::start(agent, runner, home, arguments(agent)?)?;
    let limits = tokio::time::timeout(READ_TIME, ask(&mut process, agent))
        .await
        .map_err(|_| format!("{} did not report its usage in time.", agent.label()))??;
    process.finish().await;
    Ok(limits)
}

fn arguments(agent: Agent) -> Result<&'static [&'static str], String> {
    Ok(match agent {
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
        Agent::Copilot => COPILOT_SERVER,
        Agent::Antigravity => &["usage", "--json"],
        Agent::Cursor | Agent::Opencode => {
            return Err(format!(
                "Kodosi reads no plan usage from {}.",
                agent.label()
            ));
        }
    })
}

async fn ask(process: &mut Process, agent: Agent) -> Result<Vec<UsageLimit>, String> {
    match agent {
        Agent::Claude => {
            while let Some(message) = process.line().await? {
                if let Some(report) = message.get("usage_report") {
                    return Ok(claude(report));
                }
                if message.get("type").and_then(Value::as_str) == Some("result") {
                    return Ok(Vec::new());
                }
            }
            Err(server::ended(agent))
        }
        Agent::Codex => {
            process
                .send_line(&json!({
                    "method": "initialize",
                    "id": 0,
                    "params": {"clientInfo": {"name": "kodosi", "title": "Kodosi", "version": env!("CARGO_PKG_VERSION")}},
                }))
                .await?;
            process.line_answer(agent, 0).await?;
            process.send_line(&json!({"method": "initialized"})).await?;
            process
                .send_line(&json!({"method": "account/rateLimits/read", "id": 1}))
                .await?;
            Ok(codex(&process.line_answer(agent, 1).await?))
        }
        Agent::Copilot => Ok(copilot(
            &process.request(agent, 1, "account.getQuota").await?,
        )),
        Agent::Antigravity => {
            let reply = process.line().await?.ok_or_else(|| server::ended(agent))?;
            let now = crate::identity::now_ms();
            Ok(antigravity_plan(&reply, now, now)
                .map(|plan| plan.reading().limits)
                .unwrap_or_default())
        }
        Agent::Cursor | Agent::Opencode => Ok(Vec::new()),
    }
}

fn claude(report: &Value) -> Vec<UsageLimit> {
    report
        .pointer("/rate_limits/limits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
            let minutes = match (text("kind"), text("group")) {
                ("session", _) | (_, "session") => Some(SESSION_MINUTES),
                (_, "weekly") => Some(WEEK_MINUTES),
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
                    minutes,
                    row.get("percent")?.as_f64()?,
                    matches!(text("severity"), "warning" | "critical"),
                    false,
                )?
            })
        })
        .collect()
}

pub(crate) fn claude_limits(windows: &Value) -> Vec<UsageLimit> {
    windows
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|window| {
            let minutes = match window.get("kind")?.as_str()? {
                "five_hour" => SESSION_MINUTES,
                "seven_day" => WEEK_MINUTES,
                _ => return None,
            };
            Some(UsageLimit {
                resets_at_ms: window
                    .get("resetsAt")
                    .and_then(Value::as_str)
                    .and_then(rfc3339_ms),
                ..limit(
                    Some(minutes),
                    window.get("percentUsed")?.as_f64()?,
                    false,
                    false,
                )?
            })
        })
        .collect()
}

pub(crate) fn codex(result: &Value) -> Vec<UsageLimit> {
    let Some(snapshot) = result
        .pointer("/rateLimitsByLimitId/codex")
        .or_else(|| result.get("rateLimits"))
    else {
        return Vec::new();
    };
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|window| {
            let window = snapshot.get(window)?;
            let minutes = window.get("windowDurationMins")?.as_u64()?;
            let minutes = u32::try_from(minutes).ok()?;
            Some(UsageLimit {
                resets_at_ms: window
                    .get("resetsAt")
                    .and_then(Value::as_u64)
                    .and_then(|seconds| seconds.checked_mul(1000)),
                ..limit(
                    Some(minutes),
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

pub(crate) fn copilot_limits(quota: &Value) -> Vec<UsageLimit> {
    let resets_at_ms = quota.get("resetDateEpochMs").and_then(Value::as_u64);
    copilot_plan(quota, resets_at_ms)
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

fn antigravity_window(window: &str) -> Option<u32> {
    match window {
        "5h" => Some(SESSION_MINUTES),
        "weekly" => Some(WEEK_MINUTES),
        _ => None,
    }
}

pub(crate) fn antigravity_plan(
    result: &Value,
    read_at_ms: u64,
    now_ms: u64,
) -> Option<GroupedPlan> {
    let groups = result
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
                    let minutes = antigravity_window(bucket.get("window")?.as_str()?)?;
                    let left = bucket.get("remaining_fraction")?.as_f64()?;
                    Some(UsageLimit {
                        scope: scope.clone(),
                        resets_at_ms: bucket
                            .get("reset_time")
                            .and_then(Value::as_str)
                            .and_then(rfc3339_ms),
                        ..limit(Some(minutes), (1.0 - left) * 100.0, false, false)?
                    })
                })
                .filter(|limit| limit.active_at(now_ms))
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
            (!limits.is_empty()).then(|| UsageGroup { models, limits })
        })
        .collect::<Vec<_>>();
    (!groups.is_empty()).then_some(GroupedPlan { read_at_ms, groups })
}

pub(crate) fn antigravity_status(status: &Value, now_ms: u64) -> Option<PlanReading> {
    let account = status
        .get("email")
        .and_then(Value::as_str)
        .filter(|email| {
            !email.is_empty()
                && email.chars().count() <= MAX_ACCOUNT_CHARS
                && !email.chars().any(char::is_control)
        })?;
    let limits = status
        .get("quota")?
        .as_object()?
        .iter()
        .filter(|(_, bucket)| bucket.get("disabled").and_then(Value::as_bool) != Some(true))
        .filter_map(|(id, bucket)| {
            let left = bucket.get("remaining_fraction")?.as_f64()?;
            let (group, window) = id.rsplit_once('-')?;
            let minutes = antigravity_window(window)?;
            let scope = match group {
                "gemini" => "Gemini",
                "3p" => "Claude / GPT",
                _ => group,
            };
            Some(UsageLimit {
                scope: Some(scope_name(scope)?),
                resets_at_ms: bucket
                    .get("reset_time")
                    .and_then(Value::as_str)
                    .and_then(rfc3339_ms),
                ..limit(Some(minutes), (1.0 - left) * 100.0, false, false)?
            })
        })
        .collect::<Vec<_>>();
    (!limits.is_empty()).then(|| PlanReading {
        agent: Agent::Antigravity,
        account: Some(account.to_owned()),
        read_at_ms: now_ms,
        limits,
    })
}

fn limit(minutes: Option<u32>, percent: f64, warned: bool, continues: bool) -> Option<UsageLimit> {
    if !percent.is_finite() || minutes == Some(0) {
        return None;
    }
    // Rounding 99.5% to 100 tells people their last requests are gone.
    let used = if percent >= 100.0 {
        100
    } else {
        percent.round().clamp(0.0, 99.0) as u8
    };
    let level = if used >= 100 && !continues {
        UsageLevel::Reached
    } else if warned || used >= NEAR {
        UsageLevel::Near
    } else {
        UsageLevel::Normal
    };
    Some(UsageLimit {
        minutes,
        scope: None,
        model: None,
        used,
        level,
        resets_at_ms: None,
    })
}

fn claude_model(name: String) -> String {
    claude_alias(&name).map_or(name, str::to_owned)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exhausted_plan_can_show_a_reached_limit() {
        let last = limit(None, 99.99, false, false).unwrap();
        assert_eq!((last.used, last.level), (99, UsageLevel::Near));
        assert_eq!(
            limit(None, 100.0, false, false).unwrap().level,
            UsageLevel::Reached
        );
        assert_eq!(
            limit(None, 100.0, false, true).unwrap().level,
            UsageLevel::Near
        );
        assert!(limit(None, f64::NAN, false, false).is_none());
    }

    #[test]
    fn switching_models_does_not_bring_an_expired_window_back() {
        let usage = json!({"command":{"data":{"groups":[{
            "description":"Models: Pro, Flash",
            "buckets":[
                {"window":"5h","remaining_fraction":0.0,"reset_time":"1970-01-01T00:02:00Z"},
                {"window":"weekly","remaining_fraction":0.75,"reset_time":"1970-01-01T00:03:00Z"}
            ]
        }]}}});
        let plan = antigravity_plan(&usage, 100_000, 100_000).unwrap();
        assert_eq!(plan.for_model("Pro", 119_999).len(), 2);
        assert_eq!(plan.for_model("Flash", 120_000), plan.reading().limits[1..]);
        assert!(plan.for_model("Other", 120_000).is_empty());
        assert!(plan.for_model("Pro", 180_000).is_empty());
    }

    #[test]
    fn codex_windows_keep_their_minutes_and_expire_independently() {
        let windows = json!({
            "primary": {"usedPercent": 100, "windowDurationMins": 15, "resetsAt": 120},
            "secondary": {"usedPercent": 40, "windowDurationMins": 10080, "resetsAt": 180}
        });
        let limits = codex(&json!({"rateLimitsByLimitId": {"codex": windows}}));
        assert_eq!(codex(&json!({"rateLimits": windows})), limits);
        let usage = AccountUsage {
            agent: Agent::Codex,
            account: "test".into(),
            limits,
            read_at_ms: 110_000,
        };
        let before = current(usage, 119_999).unwrap();
        assert_eq!(before.limits[0].minutes, Some(15));
        assert_eq!(before.limits[0].resets_at_ms, Some(120_000));
        let after = current(before, 120_000).unwrap();
        assert_eq!(after.limits.len(), 1);
        assert_eq!(after.limits[0].minutes, Some(WEEK_MINUTES));
        assert!(current(after, 180_000).is_none());
    }
}
