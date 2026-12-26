use std::path::Path;

use serde_json::Value;

use super::{Background, Chat, Flag, Known, Mode, ModelLine, PLAIN, Package, Plan};
use crate::{
    agents::{
        Agent, AgentModels, Output, Permissions, UsageLimit,
        host::{
            accounts::read_json,
            manage::{Current, page},
            models::{Cli, levels, listed_values, model},
            server::Process,
            usage::{SESSION_MINUTES, WEEK_MINUTES, limit, moment, scope_name},
        },
    },
    provider::{claude_background, claude_keeps, claude_shown},
};

const QUIET: &str = r#"{"viewMode":"focus","tui":"fullscreen","showThinkingSummaries":false,"spinnerTipsEnabled":false,"showTurnDuration":false,"prefersReducedMotion":true,"feedbackSurveyRate":0,"promptSuggestionEnabled":false}"#;
const DETAILED: &str = r#"{"viewMode":"verbose","showThinkingSummaries":true}"#;
const MODELS: [(&str, &str); 4] = [
    ("fable", "Fable"),
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
];

pub(super) static KNOWN: Known = Known {
    home: Some((".claude", "CLAUDE_CONFIG_DIR")),
    account_files: &[".claude.json"],
    identity,
    install: if cfg!(windows) {
        "irm https://claude.ai/install.ps1 | iex"
    } else {
        "curl -fsSL https://claude.ai/install.sh | bash"
    },
    brew: Some("claude-code"),
    package: Some(Package {
        name: |now| ("@anthropic-ai/claude-code", tag(now)),
        needs_script: true,
    }),
    newest: |web, now| {
        let url = format!(
            "https://downloads.claude.ai/claude-code-releases/{}",
            tag(now)
        );
        Box::pin(async move { page(web, &url).await })
    },
    effort_flag: Some(("--effort", "")),
    name_flag: Some(("--name", &[])),
    permissions: Mode {
        starts: &[
            (Permissions::Ask, &["--permission-mode", "manual"]),
            (Permissions::Auto, &["--permission-mode", "auto"]),
            (
                Permissions::Unrestricted,
                &["--dangerously-skip-permissions"],
            ),
        ],
        flags: &[
            Flag::Alone(
                "--dangerously-skip-permissions",
                Some(Permissions::Unrestricted),
            ),
            Flag::Word(
                "--permission-mode",
                "",
                &[
                    ("manual", Permissions::Ask),
                    ("default", Permissions::Ask),
                    ("auto", Permissions::Auto),
                    ("bypassPermissions", Permissions::Unrestricted),
                ],
            ),
            Flag::Alone("--allow-dangerously-skip-permissions", None),
        ],
        ..Mode::NONE
    },
    output: Mode {
        starts: &[
            (Output::Quiet, &["--settings", QUIET]),
            (Output::Standard, &[]),
            (Output::Detailed, &["--settings", DETAILED]),
        ],
        flags: &[
            Flag::Member(
                "--settings",
                r#"{"viewMode""#,
                "viewMode",
                &[("focus", Output::Quiet), ("verbose", Output::Detailed)],
            ),
            Flag::Alone("--verbose", Some(Output::Detailed)),
        ],
        usual: Some(Output::Standard),
        ..Mode::NONE
    },
    fast: Mode {
        starts: &[
            (true, &["--fast-mode", "on"]),
            (false, &["--fast-mode", "off"]),
        ],
        lines: &[(true, "/fast on"), (false, "/fast off")],
        flags: &[Flag::Word(
            "--fast-mode",
            "",
            &[("on", true), ("off", false)],
        )],
        ..Mode::NONE
    },
    model_line: Some(ModelLine::Apart),
    resume: Some("--resume"),
    lists_conversations: true,
    shown: |account, front, _| claude_shown(account, front.group?),
    background: Some(Background {
        word: "attach",
        session: claude_background,
    }),
    keeps: claude_keeps,
    chat: Chat::Linked,
    questions: &["Switch model?", "Change effort level?"],
    model_named: alias,
    model_called: called,
    models: |cli| Box::pin(models(cli)),
    plan: Some(Plan {
        arguments: &[
            "--safe-mode",
            "-p",
            "/usage",
            "--output-format",
            "stream-json",
            "--verbose",
            "--no-session-persistence",
        ],
        is_asked: false,
        read: |process| Box::pin(plan(process)),
    }),
    ..PLAIN
};

fn tag(now: &Current) -> &'static str {
    match now.channel.as_deref() {
        Some("stable") => "stable",
        _ => "latest",
    }
}

fn identity(home: &Path, folder: &Path) -> Option<String> {
    let place = if folder == home.join(".claude") {
        home
    } else {
        folder
    };
    let account = read_json(&place.join(".claude.json"))?;
    account["oauthAccount"]["emailAddress"]
        .as_str()
        .map(str::to_owned)
}

fn alias(name: &str) -> Option<&str> {
    name.split(|letter: char| !letter.is_alphanumeric())
        .find_map(|word| {
            MODELS
                .iter()
                .find(|(_, label)| label.eq_ignore_ascii_case(word))
        })
        .map(|(id, _)| *id)
}

/// "Opus 4.6" for `claude-opus-4-6[1m]`.
fn called(id: &str) -> Option<String> {
    let mut parts = id.split('[').next()?.split('-');
    let (_, label) = parts.find_map(|part| MODELS.iter().find(|(alias, _)| *alias == part))?;
    let numbers = |part: &&str| {
        (1..=2).contains(&part.len()) && part.bytes().all(|digit| digit.is_ascii_digit())
    };
    let version: Vec<_> = parts.take_while(numbers).collect();
    Some(if version.is_empty() {
        (*label).to_owned()
    } else {
        format!("{label} {}", version.join("."))
    })
}

async fn models(cli: &Cli<'_>) -> AgentModels {
    let help = cli.run(&["--help"]).await.unwrap_or_default();
    let efforts = listed_values(&help, "--effort");
    AgentModels {
        models: MODELS
            .iter()
            .filter_map(|(id, label)| model(Agent::Claude, id, label, efforts.clone()))
            .collect(),
        efforts: levels(Agent::Claude, efforts),
    }
}

async fn plan(process: &mut Process) -> Result<Vec<UsageLimit>, String> {
    loop {
        let message = process.line().await?;
        if let Some(report) = message.get("usage_report") {
            let rows = report.pointer("/rate_limits/limits");
            return Ok(rows
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(row)
                .collect());
        }
        if message["type"] == "result" {
            return Ok(Vec::new());
        }
    }
}

fn row(row: &Value) -> Option<UsageLimit> {
    let minutes = match (row["kind"].as_str(), row["group"].as_str()) {
        (Some("session"), _) | (_, Some("session")) => Some(SESSION_MINUTES),
        (_, Some("weekly")) => Some(WEEK_MINUTES),
        (_, Some("monthly")) => None,
        _ => return None,
    };
    let scope = &row["scope"];
    let model = scope_name(&scope["model"]["display_name"]);
    let scope = match (&model, scope) {
        (Some(model), _) => Some(model.clone()),
        (None, Value::Null) => None,
        (None, scope) => Some(scope_name(&scope["surface"]["display_name"])?),
    };
    let warned = matches!(row["severity"].as_str(), Some("warning" | "critical"));
    Some(UsageLimit {
        model: model.map(|name| alias(&name).unwrap_or(&name).to_owned()),
        resets_at_ms: moment(&row["resets_at"]),
        ..limit(minutes, scope, row["percent"].as_f64()?, warned, false)?
    })
}

pub(crate) fn claude_limits(windows: &Value) -> Vec<UsageLimit> {
    let windows = windows.as_array().into_iter().flatten();
    windows
        .filter_map(|window| {
            let minutes = match window["kind"].as_str()? {
                "five_hour" => SESSION_MINUTES,
                "seven_day" => WEEK_MINUTES,
                _ => return None,
            };
            Some(UsageLimit {
                resets_at_ms: moment(&window["resetsAt"]),
                ..limit(
                    Some(minutes),
                    None,
                    window["percentUsed"].as_f64()?,
                    false,
                    false,
                )?
            })
        })
        .collect()
}
