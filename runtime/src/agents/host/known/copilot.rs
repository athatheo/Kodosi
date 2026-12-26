pub(in crate::agents::host) mod extension;

use std::path::Path;

use semver::Version;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::{Chat, Flag, Known, Mode, ModelLine, PLAIN, Package, Plan};
use crate::{
    agents::{
        Agent, AgentModels, ModelContext, Permissions, UsageLimit,
        host::{
            Runner,
            accounts::read_text,
            copilot_words,
            manage::{Current, newest_release, package_version, page, version_in},
            models::{Cli, MOST_MODELS, every_level, levels, listed_values, model},
            server::{COPILOT_SERVER, Process},
            shell::RUN_TIME,
            usage::{limit, moment},
        },
    },
    provider::copilot_shown,
};

pub(super) static KNOWN: Known = Known {
    home: Some((".copilot", "COPILOT_HOME")),
    account_files: &["config.json"],
    identity,
    install: if cfg!(windows) {
        "winget install GitHub.Copilot"
    } else {
        "curl -fsSL https://gh.io/copilot-install | bash"
    },
    install_folder: Some("PREFIX"),
    winget: Some("GitHub.Copilot"),
    package: Some(Package {
        name: package,
        needs_script: false,
    }),
    newest: |web, now| Box::pin(newest(web, now)),
    prompt_flag: Some("-i"),
    effort_flag: Some(("--reasoning-effort", "")),
    context_flag: Some("--context"),
    name_flag: Some(("--name", &['"'])),
    permissions: Mode {
        starts: &[
            (Permissions::Ask, &[]),
            (Permissions::Unrestricted, &["--yolo"]),
        ],
        lines: &[
            (Permissions::Ask, "/permissions default"),
            (Permissions::Auto, "/permissions assisted"),
            (Permissions::Unrestricted, "/permissions allow-all"),
        ],
        flags: &[
            Flag::Alone("--yolo", Some(Permissions::Unrestricted)),
            Flag::Alone("--allow-all", Some(Permissions::Unrestricted)),
            Flag::Alone("--allow-all-tools", Some(Permissions::Ask)),
            Flag::Alone("--allow-all-paths", Some(Permissions::Ask)),
            Flag::Alone("--allow-all-urls", Some(Permissions::Ask)),
        ],
        usual: Some(Permissions::Ask),
    },
    model_line: Some(ModelLine::Together("--effort=", "--context=")),
    resume: Some("--resume="),
    lists_conversations: true,
    shown: |account, front, _| copilot_shown(account, front.group?),
    chat: Chat::Linked,
    chat_note: extension::chat_note,
    questions: &["Do you trust the files in this folder?"],
    model_named: |name| Some(name),
    note_words: |notes| copilot_words(&notes.folder),
    prepare: |_, account, folder| match account.zip(folder) {
        Some((account, folder)) => extension::allow(account, folder),
        None => Ok(()),
    },
    models: |cli| Box::pin(models(cli)),
    plan: Some(Plan {
        arguments: COPILOT_SERVER,
        is_asked: true,
        read: |process| Box::pin(plan(process)),
    }),
    ..PLAIN
};

fn identity(_: &Path, folder: &Path) -> Option<String> {
    let text = read_text(&folder.join("config.json"))?;
    let json = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<String>();
    let account: Value = serde_json::from_str(&json).ok()?;
    account["lastLoggedInUser"]["login"]
        .as_str()
        .map(str::to_owned)
}

fn takes_prereleases(now: &Current) -> bool {
    match now.channel.as_deref() {
        Some("stable") => false,
        Some("prerelease") => true,
        _ => {
            let version = now
                .version
                .as_deref()
                .and_then(|now| Version::parse(now).ok());
            version.is_some_and(|version| !version.pre.is_empty())
        }
    }
}

fn package(now: &Current) -> (&'static str, &'static str) {
    let prerelease = takes_prereleases(now);
    let tag = if prerelease { "prerelease" } else { "latest" };
    ("@github/copilot", tag)
}

async fn newest(web: &reqwest::Client, now: &Current) -> Option<String> {
    if now.route.is_package() {
        package_version(web, package(now)).await
    } else if takes_prereleases(now) {
        let releases = page(web, "https://github.com/github/copilot-cli/releases.atom").await?;
        newest_with_prereleases(&releases, now.version.as_deref())
    } else {
        newest_release(web, "github/copilot-cli").await
    }
}

/// A stable release counts only when its number is higher, so that nobody goes back to it from its prerelease.
fn newest_with_prereleases(releases: &str, installed: Option<&str>) -> Option<String> {
    let number = |version: &Version| (version.major, version.minor, version.patch);
    let installed = installed.and_then(|version| Version::parse(version).ok());
    releases
        .split("/releases/tag/")
        .skip(1)
        .filter_map(|rest| {
            let tag = rest.split(['"', '\'', '<', '&', ' ', '\n', '\r']).next()?;
            Version::parse(&version_in(tag)?).ok()
        })
        .filter(|version| {
            let higher = |now: &Version| number(version) > number(now);
            !version.pre.is_empty() || installed.as_ref().is_some_and(higher)
        })
        .max_by(Version::cmp_precedence)
        .map(|version| version.to_string())
}

async fn models(cli: &Cli<'_>) -> AgentModels {
    let listed = listed(cli).await.unwrap_or_default();
    if !listed.models.is_empty() {
        return listed;
    }
    let (config, help) = tokio::join!(cli.run(&["help", "config"]), cli.run(&["--help"]));
    let efforts = listed_values(&help.unwrap_or_default(), "--reasoning-effort");
    let config = config.unwrap_or_default();
    let ids = config
        .lines()
        .skip_while(|line| !line.trim_start().starts_with("`model`:"))
        .skip(1)
        .map_while(|line| line.trim().strip_circumfix("- \"", '"'))
        .take(MOST_MODELS);
    AgentModels {
        models: ids
            .filter_map(|id| model(Agent::Copilot, id, id, efforts.clone()))
            .collect(),
        efforts: levels(Agent::Copilot, efforts),
    }
}

async fn listed(cli: &Cli<'_>) -> Option<AgentModels> {
    let runner = Runner::usual(cli.facts, Agent::Copilot)?;
    let mut server =
        Process::start(Agent::Copilot, &runner, cli.home, COPILOT_SERVER, true).ok()?;
    let answer = timeout(RUN_TIME, server.request("models.list", json!({}))).await;
    let listed = answer.ok()?;
    server.finish().await;
    let listed = listed.ok()?;
    let entries = listed["models"].as_array().into_iter().flatten();
    let models = entries.take(MOST_MODELS).filter_map(|entry| {
        let id = entry["id"].as_str()?;
        let levels = entry["supportedReasoningEfforts"].as_array();
        let levels = levels.into_iter().flatten().filter_map(Value::as_str);
        let name = entry["name"].as_str().unwrap_or(id);
        let mut model = model(
            Agent::Copilot,
            id,
            name,
            levels.map(str::to_owned).collect(),
        )?;
        model.contexts = contexts(&entry["billing"]["tokenPrices"]).unwrap_or_default();
        Some(model)
    });
    let models = models.collect::<Vec<_>>();
    Some(AgentModels {
        efforts: every_level(&models),
        models,
    })
}

fn contexts(usual: &Value) -> Option<Vec<ModelContext>> {
    let long = usual.get("longContext")?;
    let window = |prices: &Value| {
        let tokens = prices["maxPromptTokens"].as_u64()?;
        (tokens > 0).then(|| window_label(tokens))
    };
    let costs_more = [
        "inputPrice",
        "outputPrice",
        "cacheReadPrice",
        "cacheWritePrice",
    ]
    .into_iter()
    .any(|price| long[price].as_f64() > usual[price].as_f64() && usual[price].is_number());
    Some(vec![
        ModelContext {
            id: "default".to_owned(),
            label: window(usual)?,
            costs_more: false,
        },
        ModelContext {
            id: "long_context".to_owned(),
            label: window(long)?,
            costs_more,
        },
    ])
}

fn window_label(tokens: u64) -> String {
    let thousands = (tokens + 500) / 1000;
    if thousands < 1000 {
        return format!("{thousands}K");
    }
    let hundredths = (tokens + 5_000) / 10_000;
    let millions = format!("{}.{:02}", hundredths / 100, hundredths % 100);
    let millions = millions.trim_end_matches('0').trim_end_matches('.');
    format!("{millions}M")
}

async fn plan(process: &mut Process) -> Result<Vec<UsageLimit>, String> {
    let answer = process.request("account.getQuota", json!({})).await?;
    let quota = &answer["quotaSnapshots"]["premium_interactions"];
    Ok(limits(quota, moment(&quota["resetDate"])))
}

pub(crate) fn copilot_limits(quota: &Value) -> Vec<UsageLimit> {
    limits(quota, quota["resetDateEpochMs"].as_u64())
}

fn limits(quota: &Value, resets_at_ms: Option<u64>) -> Vec<UsageLimit> {
    let remaining = quota["remainingPercentage"]
        .as_f64()
        .filter(|_| quota["isUnlimitedEntitlement"] != true);
    let continues = quota["usageAllowedWithExhaustedQuota"] == true;
    remaining
        .and_then(|remaining| limit(None, None, 100.0 - remaining, false, continues))
        .map(|limit| UsageLimit {
            resets_at_ms,
            ..limit
        })
        .into_iter()
        .collect()
}
