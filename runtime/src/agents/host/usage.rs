//! How much of its plan each signed-in account of this computer has used.

use std::time::{Duration, Instant};

use futures_util::{StreamExt as _, stream};
use serde_json::Value;

use super::{
    Launcher,
    accounts::AgentHere,
    runner,
    server::{Process, in_time},
    shell,
};
use crate::{
    agents::{Agent, AgentAccount, PlanUsage, UsageLevel, UsageLimit},
    clock::now_ms,
    text::Text,
};

/// What was read of a plan is good for this long, and so is what a session said of it.
pub(super) const PLAN_LIFE: Duration = Duration::from_mins(1);
const READS_AT_ONCE: usize = 3;
const MOST_SCOPE_CHARS: usize = 32;
const NEAR: u8 = 80;
pub(super) const SESSION_MINUTES: u32 = 5 * 60;
const DAY_MINUTES: u32 = 24 * 60;
pub(super) const WEEK_MINUTES: u32 = 7 * DAY_MINUTES;

/// What a session's agent said about its plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanReading {
    pub(crate) agent: Agent,
    pub(crate) account: Option<String>,
    pub(crate) read_at_ms: u64,
    pub(crate) limits: Vec<UsageLimit>,
}

impl AgentHere {
    /// The accounts whose plan can be read. Antigravity CLI tells only itself whether it is signed
    /// in.
    pub(super) fn with_plan(&self) -> impl Iterator<Item = (Agent, AgentAccount)> {
        let agent = self.agent;
        let has_plan = move |own: &&AgentAccount| {
            let signed_in = own.identity.is_some() || agent == Agent::Antigravity;
            signed_in && agent.known().plan.is_some()
        };
        let accounts = self.accounts.iter().filter(has_plan);
        accounts.map(move |own| (agent, own.clone()))
    }
}

impl UsageLimit {
    pub(crate) fn active_at(&self, now_ms: u64) -> bool {
        self.resets_at_ms.is_none_or(|reset| reset > now_ms)
    }
}

impl Launcher {
    /// Reads the plans of these accounts, unless the last reading is good.
    pub(super) async fn read_plans(
        &self,
        accounts: Vec<(Agent, AgentAccount)>,
        is_good: impl Fn(Instant) -> bool,
        reported: &[PlanReading],
    ) {
        let is_good = &is_good;
        let reading = stream::iter(accounts).for_each_concurrent(
            READS_AT_ONCE,
            |(agent, account)| async move {
                let kept = self.plans.of((agent, account.clone()));
                let last = kept.last().and_then(|(_, usage)| usage);
                let reading = self.plan(agent, &account, last, reported);
                kept.get(|at, _| is_good(at), reading).await;
            },
        );
        reading.await;
    }

    async fn plan(
        &self,
        agent: Agent,
        account: &AgentAccount,
        last: Option<PlanUsage>,
        reported: &[PlanReading],
    ) -> Option<PlanUsage> {
        if agent == Agent::Antigravity {
            let said = said_by_sessions(agent, reported).filter(|said| {
                Duration::from_millis(now_ms().saturating_sub(said.read_at_ms)) < PLAN_LIFE
            });
            if said.is_some() || !self.is_antigravity_signed_in().await {
                return said;
            }
        }
        match self.read_plan(agent, account).await {
            Ok(limits) => Some(PlanUsage {
                limits,
                read_at_ms: now_ms(),
            }),
            Err(error) => {
                tracing::warn!(%error, agent = agent.name(), "plan usage not read; the last reading stays");
                // The one of Antigravity CLI could be of another account.
                last.filter(|_| agent != Agent::Antigravity)
            }
        }
    }

    /// What is known of an account's plan now, and whether it was not read yet.
    pub(super) fn plan_of(
        &self,
        agent: Agent,
        account: &AgentAccount,
    ) -> (Option<PlanUsage>, bool) {
        let read = self.plans.last(&(agent, account.clone()));
        let has_plan = agent.known().plan.is_some() && account.identity.is_some();
        let pending = has_plan && read.is_none();
        let now = now_ms();
        let usage = read.and_then(|(_, usage)| usage).map(|usage| PlanUsage {
            limits: usage
                .limits
                .into_iter()
                .filter(|limit| limit.active_at(now))
                .collect(),
            ..usage
        });
        (usage.filter(|usage| !usage.limits.is_empty()), pending)
    }

    async fn read_plan(
        &self,
        agent: Agent,
        account: &AgentAccount,
    ) -> Result<Vec<UsageLimit>, String> {
        let label = agent.label();
        let plan = agent.known().plan.as_ref();
        let plan = plan.ok_or_else(|| format!("Kodosi reads no plan usage from {label}."))?;
        let runner = runner(&self.shell, &self.home, agent, account)
            .await
            .ok_or_else(|| agent.not_installed().to_string())?;
        if agent == Agent::Codex {
            self.until_codex_answers(&runner).await;
        }
        let mut process =
            Process::start(agent, &runner, &self.home, plan.arguments, plan.is_asked)?;
        let limits = in_time(agent, (plan.read)(&mut process)).await?;
        process.finish().await;
        Ok(limits)
    }

    /// Only `--status` is safe before a sign-in.
    async fn is_antigravity_signed_in(&self) -> bool {
        let facts = shell::facts(&self.shell, false).await;
        let Some(program) = facts.executable(Agent::Antigravity.program()) else {
            return false;
        };
        let status = facts.run(&program, &["login", "--status"]).await;
        status.is_some_and(|status| !status.trim().is_empty())
    }
}

/// The newest that the sessions of an agent say, unless they are signed in to different accounts.
pub(super) fn said_by_sessions(agent: Agent, reported: &[PlanReading]) -> Option<PlanUsage> {
    let readings = reported.iter().filter(|reading| reading.agent == agent);
    let mut accounts = readings
        .clone()
        .filter_map(|reading| reading.account.as_ref());
    let account = accounts.next();
    if accounts.any(|other| Some(other) != account) {
        return None;
    }
    let newest = readings
        .filter(|reading| reading.account.as_ref() == account)
        .max_by_key(|reading| reading.read_at_ms)?;
    Some(PlanUsage {
        limits: newest.limits.clone(),
        read_at_ms: newest.read_at_ms,
    })
}

/// One limit. Only a plan that is used up shows as full.
/// `minutes` is how long the limit counts, a month when it has none, and `scope` what it counts, everything when it has none.
pub(super) fn limit(
    minutes: Option<u32>,
    scope: Option<String>,
    percent: f64,
    warned: bool,
    continues: bool,
) -> Option<UsageLimit> {
    if !percent.is_finite() || minutes == Some(0) {
        return None;
    }
    let used = if percent >= 100.0 {
        100
    } else {
        percent.round().clamp(0.0, 99.0) as u8
    };
    let span = Span::of(minutes);
    let period = span.short();
    let whole = span.in_words(scope.as_deref());
    Some(UsageLimit {
        minutes,
        window: match (&scope, &span) {
            (None, _) => period.clone(),
            (Some(scope), Span::Month) => Text::verbatim(scope.clone()),
            (Some(scope), _) => text!("{scope} · {period}", scope = scope, period = &period),
        },
        spoken: text!("{limit}: {used}% used", limit = whole, used = used),
        period,
        scope,
        model: None,
        used,
        level: if used >= 100 && !continues {
            UsageLevel::Reached
        } else if warned || used >= NEAR {
            UsageLevel::Near
        } else {
            UsageLevel::Normal
        },
        resets_at_ms: None,
    })
}

/// How long a limit counts, in the unit that a person would say.
enum Span {
    Month,
    Week,
    Days(u32),
    Hours(u32),
    Minutes(u32),
}

impl Span {
    fn of(minutes: Option<u32>) -> Self {
        match minutes {
            None => Self::Month,
            Some(WEEK_MINUTES) => Self::Week,
            Some(minutes) if minutes > DAY_MINUTES && minutes % DAY_MINUTES == 0 => {
                Self::Days(minutes / DAY_MINUTES)
            }
            Some(minutes) if minutes % 60 == 0 => Self::Hours(minutes / 60),
            Some(minutes) => Self::Minutes(minutes),
        }
    }

    fn short(&self) -> Text {
        match *self {
            Self::Month => text!("month"),
            Self::Week => text!("week"),
            Self::Hours(24) => text!("day"),
            Self::Days(count) => text!("{count}d", count = count),
            Self::Hours(count) => text!("{count}h", count = count),
            Self::Minutes(count) => text!("{count}m", count = count),
        }
    }

    fn in_words(&self, scope: Option<&str>) -> Text {
        let Some(scope) = scope else {
            return match *self {
                Self::Month => text!("This month"),
                Self::Week => text!("This week"),
                Self::Days(count) => text!("Last {count} days", count = count),
                Self::Hours(count) => text!("Last {count} hours", count = count),
                Self::Minutes(count) => text!("{count} minutes", count = count),
            };
        };
        match *self {
            Self::Month => text!("{scope}, this month", scope = scope),
            Self::Week => text!("{scope}, this week", scope = scope),
            Self::Days(count) => {
                text!("{scope}, last {count} days", scope = scope, count = count)
            }
            Self::Hours(count) => {
                text!("{scope}, last {count} hours", scope = scope, count = count)
            }
            Self::Minutes(count) => {
                text!("{scope}, {count} minutes", scope = scope, count = count)
            }
        }
    }
}

pub(super) fn moment(text: &Value) -> Option<u64> {
    let format = &time::format_description::well_known::Rfc3339;
    let moment = time::OffsetDateTime::parse(text.as_str()?, format).ok()?;
    u64::try_from(moment.unix_timestamp_nanos() / 1_000_000).ok()
}

pub(super) fn scope_name(name: &Value) -> Option<String> {
    let name = name.as_str()?.trim();
    (!name.is_empty()
        && name.chars().count() <= MOST_SCOPE_CHARS
        && !name.chars().any(char::is_control))
    .then(|| name.to_owned())
}
