use std::{path::Path, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD_INDIFFERENT};
use serde_json::{Value, json};

use super::{Chat, Flag, Known, Mode, ModelLine, PLAIN, Package, Plan};
use crate::{
    Error,
    agents::{
        Agent, AgentModels, Output, Permissions, UsageLimit,
        host::{
            CODEX_VARIABLE, CONTEXT_VARIABLE, Front, Launcher, Notes, Runner,
            accounts::read_json,
            manage::newest_release,
            models::{Cli, MOST_MODELS, every_level, model},
            server::{Process, in_time},
            shell::facts,
            usage::limit,
            variable_word,
        },
    },
    provider::{codex_keeps, codex_shown},
};

/// Its own server, which answers for its plan and its conversations.
const SERVER: &[&str] = &["app-server"];
/// One that is stopped while it reads in the conversations of an earlier version blocks all others
/// of its account for a quarter of an hour.
const FIRST_ANSWER: Duration = Duration::from_mins(5);

const SANDBOXES: &[(&str, Permissions)] = &[
    ("read-only", Permissions::Ask),
    ("danger-full-access", Permissions::Unrestricted),
];

pub(super) static KNOWN: Known = Known {
    home: Some((".codex", "CODEX_HOME")),
    account_files: &["auth.json", "config.toml", "installation_id"],
    identity,
    install: if cfg!(windows) {
        "irm https://chatgpt.com/codex/install.ps1 | iex"
    } else {
        "curl -fsSL https://chatgpt.com/codex/install.sh | sh"
    },
    brew: Some("codex"),
    package: Some(Package {
        name: |_| ("@openai/codex", "latest"),
        needs_script: false,
    }),
    newest: |web, _| Box::pin(newest_release(web, "openai/codex")),
    model_flag: "-m",
    effort_flag: Some(("-c", "model_reasoning_effort=")),
    permissions: Mode {
        starts: &[
            (Permissions::Ask, &["-a", "on-request", "-s", "read-only"]),
            (Permissions::Auto, &["--approve-for-me"]),
            (
                Permissions::Unrestricted,
                &["--dangerously-bypass-approvals-and-sandbox"],
            ),
        ],
        lines: &[
            (
                Permissions::Ask,
                "/permissions :read-only --approval-policy=on-request --reviewer=user",
            ),
            (
                Permissions::Auto,
                "/permissions :workspace --approval-policy=on-request --reviewer=auto_review",
            ),
        ],
        flags: &[
            Flag::Alone(
                "--dangerously-bypass-approvals-and-sandbox",
                Some(Permissions::Unrestricted),
            ),
            Flag::Alone("--yolo", Some(Permissions::Unrestricted)),
            Flag::Alone("--approve-for-me", Some(Permissions::Auto)),
            Flag::Word("-s", "", SANDBOXES),
            Flag::Word("--sandbox", "", SANDBOXES),
            Flag::Word("-a", "", &[]),
            Flag::Word("--ask-for-approval", "", &[]),
        ],
        ..Mode::NONE
    },
    output: Mode {
        starts: &[
            (
                Output::Quiet,
                &[
                    "-c",
                    "hide_agent_reasoning=true",
                    "-c",
                    "show_raw_agent_reasoning=false",
                    "-c",
                    "model_reasoning_summary=none",
                    "-c",
                    "tui.auto_recap=false",
                    "-c",
                    "tui.show_tooltips=false",
                    "-c",
                    "tui.animations=false",
                    "-c",
                    "tui.status_line=[]",
                ],
            ),
            (Output::Standard, &[]),
            (
                Output::Detailed,
                &[
                    "-c",
                    "hide_agent_reasoning=false",
                    "-c",
                    "model_reasoning_summary=detailed",
                ],
            ),
        ],
        flags: &[
            Flag::Word("-c", "hide_agent_reasoning=", &[("true", Output::Quiet)]),
            Flag::Word("-c", "show_raw_agent_reasoning=", &[]),
            Flag::Word(
                "-c",
                "model_reasoning_summary=",
                &[("detailed", Output::Detailed)],
            ),
            Flag::Word("-c", "tui.auto_recap=", &[]),
            Flag::Word("-c", "tui.show_tooltips=", &[]),
            Flag::Word("-c", "tui.animations=", &[]),
            Flag::Word("-c", "tui.status_line=", &[]),
        ],
        usual: Some(Output::Standard),
        ..Mode::NONE
    },
    fast: Mode {
        starts: &[
            (true, &["-c", "service_tier=priority"]),
            (false, &["-c", "service_tier=default"]),
        ],
        lines: &[
            (true, "/model --speed=fast"),
            (false, "/model --speed=standard"),
        ],
        flags: &[Flag::Word(
            "-c",
            "service_tier=",
            &[
                ("fast", true),
                ("priority", true),
                ("default", false),
                ("standard", false),
            ],
        )],
        ..Mode::NONE
    },
    model_line: Some(ModelLine::Together("--reasoning=", "")),
    resume: Some("resume"),
    questions: &["Implement this plan?"],
    changes_any_time: true,
    lists_conversations: true,
    shown,
    keeps: codex_keeps,
    keeps_permissions: |notes| notes.codex_servers.is_some(),
    chat: Chat::Linked,
    model_named: |name| Some(name),
    noted,
    lacks_note,
    models: |cli| Box::pin(models(cli)),
    plan: Some(Plan {
        arguments: SERVER,
        is_asked: true,
        read: |process| Box::pin(plan(process)),
    }),
    ..PLAIN
};

fn identity(_: &Path, folder: &Path) -> Option<String> {
    let account = read_json(&folder.join("auth.json"))?;
    let token = account["tokens"]["id_token"].as_str()?;
    let claims = URL_SAFE_NO_PAD_INDIFFERENT
        .decode(token.split('.').nth(1)?)
        .ok()?;
    let claims: Value = serde_json::from_slice(&claims).ok()?;
    claims["email"].as_str().map(str::to_owned)
}

fn noted(command: &str, notes: &Notes) -> Option<String> {
    Some(if notes.codex_servers.is_some() {
        let server = variable_word(&notes.shell, "", CODEX_VARIABLE);
        format!("{command} --remote {server}")
    } else {
        let note = variable_word(&notes.shell, "developer_instructions=", CONTEXT_VARIABLE);
        format!("{command} --no-daemon -c {note}")
    })
}

fn lacks_note(arguments: &[String], _: Option<&str>, notes: &Notes) -> bool {
    let noted =
        |word: &String| word.starts_with("developer_instructions=") && word.contains("Kodosi");
    !is_served(arguments, notes) && !arguments.iter().any(noted)
}

/// Whether it works with the server that Kodosi runs for its session.
fn is_served(arguments: &[String], notes: &Notes) -> bool {
    let Some(servers) = &notes.codex_servers else {
        return false;
    };
    let mut words = arguments.iter().map(String::as_str);
    let address = words.find_map(|word| match word {
        "--remote" => Some(""),
        word => word.strip_prefix("--remote="),
    });
    let address = match address {
        Some("") => words.next(),
        joined => joined,
    };
    address.is_some_and(|address| address.starts_with(servers))
}

/// One on Kodosi's server tells its conversation through that, once it is up. What others write in
/// the same folder is not its own.
fn shown(account: &Path, front: &Front, notes: &Notes) -> Option<String> {
    if is_served(&front.arguments, notes) {
        return None;
    }
    codex_shown(account, front.group?, front.folder.as_deref())
}

async fn models(cli: &Cli<'_>) -> AgentModels {
    let listed = cli.run(&["debug", "models"]).await.unwrap_or_default();
    let listed: Value = serde_json::from_str(&listed).unwrap_or_default();
    let entries = listed["models"].as_array().into_iter().flatten();
    let mut entries = entries
        .filter(|entry| matches!(entry["visibility"].as_str(), None | Some("list")))
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry["priority"].as_i64().unwrap_or(i64::MAX));
    let models = entries.into_iter().take(MOST_MODELS).filter_map(|entry| {
        let id = entry["slug"].as_str()?;
        let levels = entry["supported_reasoning_levels"].as_array();
        let levels = levels.into_iter().flatten();
        let levels = levels.filter_map(|level| level.get("effort").unwrap_or(level).as_str());
        let name = entry["display_name"].as_str().unwrap_or(id);
        model(Agent::Codex, id, name, levels.map(str::to_owned).collect())
    });
    let models = models.collect::<Vec<_>>();
    AgentModels {
        efforts: every_level(&models),
        models,
    }
}

async fn plan(server: &mut Process) -> Result<Vec<UsageLimit>, String> {
    let limits = ask(server, "account/rateLimits/read", Value::Null).await?;
    Ok(codex_limits(&limits))
}

async fn greet(server: &mut Process) -> Result<(), String> {
    let client = json!({"name": "kodosi", "title": "Kodosi", "version": env!("CARGO_PKG_VERSION")});
    let hello = json!({"method": "initialize", "id": 0, "params": {"clientInfo": client}});
    server.send_line(&hello).await?;
    server.line_answer(0).await?;
    Ok(())
}

/// Says hello to the server, and asks it one thing.
async fn ask(server: &mut Process, method: &str, params: Value) -> Result<Value, String> {
    greet(server).await?;
    server.send_line(&json!({"method": "initialized"})).await?;
    let question = json!({"method": method, "id": 1, "params": params});
    server.send_line(&question).await?;
    server.line_answer(1).await
}

impl Launcher {
    /// Waits until a server of Codex has answered once. After an update or for a company the first
    /// one can need long, and a Codex that starts meanwhile gives up on its own after ten seconds.
    pub(in crate::agents::host) async fn until_codex_answers(&self, runner: &Runner) {
        let changed = std::fs::metadata(&runner.program).and_then(|facts| facts.modified());
        let version = (runner.program.clone(), changed.ok());
        let answered = self.codex_answered.of((version, runner.variables.clone()));
        let first = async {
            let answer = self.first_answer(runner).await;
            if let Err(error) = &answer {
                tracing::warn!(%error, "Codex's server did not answer before a session starts");
            }
            answer.is_ok()
        };
        // Who waits already goes on after a failure too. The next one asks again.
        let asked = std::time::Instant::now();
        let good = |at, answered: &bool| *answered || at >= asked;
        answered.get(good, first).await;
    }

    async fn first_answer(&self, runner: &Runner) -> Result<(), String> {
        let mut server = Process::start(Agent::Codex, runner, &self.home, SERVER, true)?;
        let answer = tokio::time::timeout(FIRST_ANSWER, greet(&mut server)).await;
        server.finish().await;
        answer.unwrap_or_else(|_| Err("no answer in time".to_owned()))
    }

    /// What the server of Codex says about the account in the person's shell. It runs only for this
    /// question.
    pub(crate) async fn ask_codex(&self, method: &str, params: Value) -> crate::Result<Value> {
        let agent = Agent::Codex;
        let runner = Runner::usual(&facts(&self.shell, false).await, agent);
        let runner = runner.ok_or_else(|| Error::Refused(agent.not_installed()))?;
        self.until_codex_answers(&runner).await;
        let server = Process::start(agent, &runner, &self.home, SERVER, true);
        let mut server = server.map_err(Error::Other)?;
        let answer = in_time(agent, ask(&mut server, method, params)).await;
        server.finish().await;
        answer.map_err(Error::Other)
    }
}

pub(crate) fn codex_limits(result: &Value) -> Vec<UsageLimit> {
    let snapshot = result
        .pointer("/rateLimitsByLimitId/codex")
        .unwrap_or(&result["rateLimits"]);
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|window| {
            let window = &snapshot[window];
            let minutes = window["windowDurationMins"].as_u64()?;
            let resets_at = window["resetsAt"].as_u64();
            Some(UsageLimit {
                resets_at_ms: resets_at.and_then(|seconds| seconds.checked_mul(1000)),
                ..limit(
                    Some(u32::try_from(minutes).ok()?),
                    None,
                    window["usedPercent"].as_f64()?,
                    false,
                    false,
                )?
            })
        })
        .collect()
}

pub(crate) fn codex_instructions(text: &str) -> String {
    use std::fmt::Write as _;

    let mut out = "developer_instructions=\"".to_owned();
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
