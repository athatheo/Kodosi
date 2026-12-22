use std::fs;
use std::path::Path;

use super::*;
#[cfg(unix)]
use super::{
    accounts, models,
    shell::{Definition, Facts},
    usage,
};

#[cfg(unix)]
struct FakeAntigravity {
    _root: tempfile::TempDir,
    data: std::path::PathBuf,
    home: std::path::PathBuf,
    shell: std::path::PathBuf,
    started: std::path::PathBuf,
    catalog: AgentCatalog,
}

#[cfg(unix)]
impl FakeAntigravity {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = kodosi_os::fs::canonicalize(dir.path()).unwrap();
        let (data, home, programs) = (root.join("data"), root.join("home"), root.join("programs"));
        for folder in [&data, &home, &programs] {
            fs::create_dir_all(folder).unwrap();
        }
        let started = root.join("started");
        let executable = |path: &Path, text: String| {
            kodosi_os::process::write_program(path, &text).unwrap();
        };
        executable(
            &programs.join("agy"),
            format!(
                r#"#!/bin/sh
printf '%s\n' "$*" >> '{started}'
case "$*" in
    models) printf 'gemini-4-neon-low  Gemini 4 Neon (Low)\ngemini-4-neon-high  Gemini 4 Neon (High)\n' ;;
    'login --status') test -f '{home}/login' && /bin/cat '{home}/login' ;;
    'usage --json') /bin/cat '{home}/usage' ;;
    *) exit 1 ;;
esac
"#,
                started = started.display(),
                home = home.display()
            ),
        );
        let shell = root.join("sh");
        executable(
            &shell,
            format!(
                r"#!/bin/sh
printf '\036kodosi-agents\npath\t%s\n\036end\n' '{programs}'
",
                programs = programs.display()
            ),
        );
        let facts = Facts {
            path: Some(programs.into()),
            variables: Vec::new(),
            definitions: Vec::new(),
        };
        let catalog = accounts::catalog(&home, &facts);
        Self {
            _root: dir,
            data,
            home,
            shell,
            started,
            catalog,
        }
    }

    fn starts(&self) -> String {
        fs::read_to_string(&self.started).unwrap_or_default()
    }
}

#[cfg(unix)]
async fn usage_shown(
    agy: &FakeAntigravity,
    readings: &usage::Readings,
    shown: &[PlanReading],
) -> Vec<AccountUsage> {
    readings
        .refresh(&agy.catalog, &agy.shell, &agy.home, shown)
        .await
        .accounts
}

#[cfg(unix)]
#[tokio::test]
async fn antigravity_usage_without_a_session_follows_the_current_sign_in() {
    let agy = FakeAntigravity::new();
    let readings = usage::Readings::default();
    let login = agy.home.join("login");
    let report = |remaining: f64| {
        fs::write(
            agy.home.join("usage"),
            serde_json::json!({"command":{"name":"usage","data":{"groups":[{
                "name":"Gemini Models","description":"Models within this group: Gemini 4 Neon",
                "buckets":[{"window":"5h","remaining_fraction":remaining},
                           {"window":"weekly","remaining_fraction":0.25}]
            }]}}})
            .to_string(),
        )
        .unwrap();
    };
    report(0.8);
    assert!(usage_shown(&agy, &readings, &[]).await.is_empty());
    assert_eq!(agy.starts(), "login --status\n");
    fs::write(&login, "Signed in as ana@example.com (Personal Account)\n").unwrap();
    let first = usage_shown(&agy, &readings, &[]).await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].account, "agy");
    assert_eq!(first[0].limits[0].used, 20);
    assert_eq!(first[0].limits[1].used, 75);
    assert_eq!(usage_shown(&agy, &readings, &[]).await, first);
    assert_eq!(agy.starts().matches("usage --json").count(), 1);
    fs::write(&login, "Signed in as sam@example.com (Personal Account)\n").unwrap();
    report(0.1);
    assert_eq!(
        usage_shown(&agy, &readings, &[]).await[0].limits[0].used,
        90
    );
    fs::remove_file(login).unwrap();
    assert!(usage_shown(&agy, &readings, &[]).await.is_empty());
    assert_eq!(agy.starts().matches("usage --json").count(), 2);
}

#[cfg(unix)]
#[tokio::test]
async fn antigravity_session_usage_never_combines_different_accounts() {
    let agy = FakeAntigravity::new();
    let readings = usage::Readings::default();
    let shown = |account: Option<&str>, read_at_ms, resets_at_ms| PlanReading {
        agent: Agent::Antigravity,
        account: account.map(str::to_owned),
        read_at_ms,
        limits: vec![UsageLimit {
            minutes: None,
            scope: Some("gemini-weekly".to_owned()),
            model: None,
            used: 6,
            level: UsageLevel::Normal,
            resets_at_ms,
        }],
    };
    let later = Some(u64::MAX);
    let at = crate::identity::now_ms();
    let ana = shown(Some("ana@example.com"), at, later);

    assert!(usage_shown(&agy, &readings, &[]).await.is_empty());
    assert_eq!(
        usage_shown(&agy, &readings, std::slice::from_ref(&ana)).await,
        [AccountUsage {
            agent: Agent::Antigravity,
            account: "agy".to_owned(),
            limits: ana.limits.clone(),
            read_at_ms: at,
        }]
    );
    assert!(
        usage_shown(
            &agy,
            &readings,
            &[ana.clone(), shown(Some("sam@example.com"), at + 1, later)]
        )
        .await
        .is_empty(),
        "sessions signed in to different accounts show no one's plan as the other's"
    );
    assert!(
        usage_shown(
            &agy,
            &readings,
            &[shown(Some("ana@example.com"), at, Some(1))]
        )
        .await
        .is_empty(),
        "a reading from before its limit reset shows nothing"
    );
    assert_eq!(
        usage_shown(&agy, &readings, &[ana, shown(None, at + 2, later)]).await[0].read_at_ms,
        at,
        "an unnamed ACP reading must not replace a known native account's quota"
    );
    assert_eq!(
        usage_shown(&agy, &readings, &[shown(None, at + 2, later)]).await[0].read_at_ms,
        at + 2,
        "an ACP-only session can still show its own reading"
    );
    assert!(agy.starts().lines().all(|args| args == "login --status"));
}

#[cfg(unix)]
#[tokio::test]
async fn antigravity_lists_its_models_only_when_the_person_asks_and_once() {
    let agy = FakeAntigravity::new();
    let launcher = std::sync::Arc::new(Launcher::load(&agy.data, &agy.home, &agy.shell));

    let unasked = launcher.models(Agent::Antigravity, false).await;
    assert!(!unasked.listed && unasked.models.is_empty());
    assert_eq!(
        agy.starts(),
        "",
        "Antigravity CLI opens the browser to sign in when it runs without a sign-in"
    );

    let asked = launcher.models(Agent::Antigravity, true).await;
    assert!(asked.listed);
    assert_eq!(
        asked
            .models
            .iter()
            .map(|model| (model.id.as_str(), model.efforts.clone()))
            .collect::<Vec<_>>(),
        [("gemini-4-neon", vec!["low".to_owned(), "high".to_owned()])]
    );
    let start = AgentStart {
        agent: Agent::Antigravity,
        account: None,
        model: Some("gemini-4-neon".to_owned()),
        effort: Some("high".to_owned()),
        context: None,
        permissions: None,
        output: None,
        fast: None,
        chat: None,
    };
    let launch = launcher.line(&start, "Copper Owl").await.unwrap();
    assert!(
        launch.line.contains("--model gemini-4-neon --effort high"),
        "{}",
        launch.line
    );
    assert!(launcher.models(Agent::Antigravity, false).await.listed);
    assert!(launcher.models(Agent::Antigravity, true).await.listed);
    assert_eq!(agy.starts(), "models\n");
}

#[test]
fn antigravity_shows_its_quota_only_while_it_is_signed_in() {
    let status = serde_json::json!({
        "email": "developer@example.com",
        "quota": {
            "gemini-weekly": {"remaining_fraction": 0.9378, "reset_time": "2026-07-06T07:50:32Z", "reset_in_seconds": 560_580},
            "3p-5h": {"remaining_fraction": 0.5},
            "claude-weekly": {"remaining_fraction": 0.1, "disabled": true},
            "credits": {"remaining_amount": 12},
        },
    });
    let reading = antigravity_status(&status, 0).unwrap();
    assert_eq!(reading.account.as_deref(), Some("developer@example.com"));
    assert_eq!(
        reading
            .limits
            .iter()
            .map(|limit| (
                limit.scope.as_deref(),
                limit.minutes,
                limit.used,
                limit.resets_at_ms.is_some()
            ))
            .collect::<Vec<_>>(),
        [
            (Some("Claude / GPT"), Some(300), 50, false),
            (Some("Gemini"), Some(10080), 6, true)
        ]
    );
    assert_eq!(
        antigravity_status(&serde_json::json!({"quota": status["quota"]}), 0),
        None,
        "a status without a signed-in account shows no plan"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_program_that_prints_without_end_lists_no_models() {
    let facts = Facts {
        path: None,
        variables: Vec::new(),
        definitions: Vec::new(),
    };
    let started = std::time::Instant::now();
    assert_eq!(
        models::run(&facts, Some(Path::new("/usr/bin/yes")), &[]).await,
        None
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[cfg(unix)]
#[test]
fn a_new_account_gets_a_private_empty_folder() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let account = accounts::add(home, Agent::Codex, " Night Shift ", &[]).expect("added");
    assert_eq!(account.name, "night-shift");
    assert_eq!(
        account.command,
        format!("env CODEX_HOME={}/.codex-night-shift codex", home.display())
    );
    let mode = fs::metadata(home.join(".codex-night-shift"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    assert!(accounts::add(home, Agent::Codex, "night shift", &[]).is_err());
    assert!(accounts::add(home, Agent::Codex, "../x", &[]).is_err());
    assert!(accounts::add(home, Agent::Cursor, "work", &[]).is_err());
    assert!(accounts::add(home, Agent::Codex, "Default", &["work".to_owned()]).is_err());
    assert_eq!(
        accounts::add(
            home,
            Agent::Codex,
            "Work",
            &["default".to_owned(), "work".to_owned()]
        )
        .unwrap_err()
        .to_string(),
        "There is already an account named work."
    );
}

#[cfg(unix)]
#[test]
fn an_account_stays_the_same_when_the_shell_picks_its_folder() {
    let root = tempfile::tempdir().unwrap();
    let [home, programs, club] = ["home", "programs", "club"].map(|name| root.path().join(name));
    for folder in [
        &programs,
        &club,
        &home.join(".claude-default"),
        &home.join(".claude-work"),
        &home.join(".claude_work"),
    ] {
        fs::create_dir_all(folder).unwrap();
    }
    kodosi_os::process::write_program(&programs.join("claude"), "#!/bin/sh\n").unwrap();
    let definition = |name: &str, text: String| Definition {
        name: name.to_owned(),
        text,
    };
    let picks = |folder: &str| vec![("CLAUDE_CONFIG_DIR".to_owned(), folder.to_owned())];
    let mut facts = Facts {
        path: Some(programs.into()),
        variables: Vec::new(),
        definitions: vec![
            definition(
                "club",
                format!("CLAUDE_CONFIG_DIR={} claude", club.display()),
            ),
            definition("usual", "CLAUDE_CONFIG_DIR=~/.claude claude".to_owned()),
        ],
    };
    let listed = |facts: &Facts| {
        accounts::catalog(&home, facts)
            .agents
            .into_iter()
            .find(|info| info.agent == Agent::Claude)
            .unwrap()
            .accounts
    };

    let accounts = listed(&facts);
    let names = accounts.iter().map(|account| account.name.as_str());
    assert_eq!(
        names.collect::<Vec<_>>(),
        ["default", "club", "default-2", "work", "work-2"]
    );
    for account in &accounts[1..] {
        facts.variables = picks(&format!("{}/", account.folder.as_deref().unwrap()));
        let picked = listed(&facts);
        assert_eq!(picked[0], *account);
        assert!(accounts[1..].iter().all(|other| picked.contains(other)));
    }

    let own = accounts[4].command.as_str();
    facts.definitions[0] = definition("claude", "command claude".to_owned());
    for (alias, command) in [
        ("claude --verbose", "claude"),
        ("CLAUDE_CONFIG_DIR=~/.claude_work claude", "claude"),
        ("CLAUDE_CONFIG_DIR=~/.claude-work claude", own),
        ("set -lx CLAUDE_CONFIG_DIR ~/.claude-work; claude", own),
    ] {
        facts.definitions[1] = definition("claude", alias.to_owned());
        let first = listed(&facts).remove(0);
        assert_eq!(
            (first.name.as_str(), first.command.as_str()),
            ("work-2", command)
        );
    }

    facts.variables = picks("~/.config/claude");
    assert_eq!(listed(&facts)[0].name, "default");
}

#[test]
fn quoted_prompts_reach_the_program_as_one_word() {
    let prompt = r#"fix "it's" $HOME `id` \ !! ‘ok’ ; exit"#;
    for (shell, arguments) in [
        ("/bin/zsh", &["-f", "-c"][..]),
        ("/bin/bash", &["--norc", "--noprofile", "-c"][..]),
        ("/bin/sh", &["-c"][..]),
    ] {
        if !Path::new(shell).exists() {
            continue;
        }
        let output = std::process::Command::new(shell)
            .args(arguments)
            .arg(format!("printf %s {}", quote(Path::new(shell), prompt)))
            .output()
            .expect("shell runs");
        assert_eq!(String::from_utf8_lossy(&output.stdout), prompt, "{shell}");
    }
    assert_eq!(quote(Path::new("/usr/bin/fish"), r"a'b\c"), r"'a\'b\\c'");
    assert_eq!(quote(Path::new("pwsh.exe"), "it's ‘x’"), "'it''s ‘‘x’’'");
    assert_eq!(
        quote(Path::new("cmd.exe"), r#"say "hi" \"#),
        r#""say \"hi\" \\""#
    );
    assert_eq!(quote(Path::new("nu"), "a'#b"), "r##'a'#b'##");
}

#[test]
fn a_prompt_with_lines_reaches_the_program_as_one_word_without_a_typed_line_break() {
    let prompt = "look at the changes:\n\t- code it's\n\n  cleanups";
    for (shell, arguments) in [
        ("/bin/zsh", &["-f", "-c"][..]),
        ("/bin/bash", &["--norc", "--noprofile", "-c"][..]),
    ] {
        if !Path::new(shell).exists() {
            continue;
        }
        let word = quote(Path::new(shell), &prompt.replace('\n', "\r\n"));
        assert!(!word.contains(['\n', '\r', '\t']), "{word}");
        let output = std::process::Command::new(shell)
            .args(arguments)
            .arg(format!("printf %s {word}"))
            .output()
            .expect("shell runs");
        assert_eq!(String::from_utf8_lossy(&output.stdout), prompt, "{shell}");
    }
    assert_eq!(quote(Path::new("/usr/bin/fish"), "a\n\tb"), r"'a'\n\t'b'");
    assert_eq!(quote(Path::new("pwsh.exe"), "a\nb"), "('a'+\"`n\"+'b')");
    assert_eq!(
        quote(Path::new("nu"), "a\nb"),
        r#"(r#'a'# ++ "\n" ++ r#'b'#)"#
    );
    assert_eq!(quote(Path::new("cmd.exe"), "a\n\tb"), r#""a  b""#);
    assert!(!CONTEXT.trim().contains(['"', '%', '\n']));
}

#[cfg(unix)]
#[test]
fn copilot_starts_with_kodosi_s_extension_and_kodosi_allows_it_for_the_folder() {
    let root = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(root.path()).unwrap();
    let folder = root.join("data root").join("agents");
    write_notes(&folder).unwrap();
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    kodosi_os::process::write_program(&bin.join("copilot"), "#!/bin/sh\nprintf '%s\\0' \"$@\"\n")
        .unwrap();
    let notes = Notes {
        shell: "/bin/sh".into(),
        folder: folder.clone(),
        ..Notes::default()
    };
    let printed = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(Agent::Copilot.with_context("copilot", &notes))
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .unwrap();
    let words = String::from_utf8(printed.stdout).unwrap();
    let plugin = folder.join("copilot");
    assert_eq!(
        words.split_terminator('\0').collect::<Vec<_>>(),
        ["--plugin-dir", plugin.to_str().unwrap(), "--experimental"]
    );
    assert!(
        plugin
            .join("extensions")
            .join("kodosi")
            .join("extension.mjs")
            .is_file()
    );

    let home = root.join("home").join(".copilot");
    let repository = root.join("shop");
    fs::create_dir_all(repository.join(".git")).unwrap();
    fs::create_dir_all(repository.join("src")).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join("permissions-config.json"),
        r#"{"locations": {"/elsewhere": {"tool_approvals": [{"kind": "write"}]}}}"#,
    )
    .unwrap();
    allow_copilot_link(&home, &repository.join("src")).unwrap();
    allow_copilot_link(&home, &repository.join("src")).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("permissions-config.json")).unwrap()).unwrap();
    assert_eq!(
        saved["locations"][repository.to_str().unwrap()]["tool_approvals"],
        serde_json::json!([{"kind": "extension-permission-access", "extensionName": "plugin:kodosi:kodosi"}]),
        "once, for the repository of the folder"
    );
    assert_eq!(
        saved["locations"]["/elsewhere"]["tool_approvals"],
        serde_json::json!([{"kind": "write"}])
    );
}

#[test]
fn kodosi_leaves_no_plugin_in_antigravity_s_folder_when_it_stops() {
    let root = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(root.path()).unwrap();
    let notes = root.join("data").join("agents");
    write_notes(&notes).unwrap();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let target = home.join(".gemini/config/plugins/kodosi");

    mount_antigravity_plugin(&home, &notes, false).unwrap();
    assert!(
        !home.join(".gemini").exists(),
        "a host that starts makes no folder for an Antigravity CLI that is not there"
    );

    mount_antigravity_plugin(&home, &notes, true).unwrap();
    assert!(target.join("hooks.json").is_file());

    unmount_antigravity_plugin(&home, &notes).unwrap();
    assert!(!target.exists());
}

#[test]
fn a_running_agent_changes_with_its_own_commands() {
    let settings = |model: Option<&str>, effort: Option<&str>, permissions| AgentSettings {
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        permissions,
        ..AgentSettings::default()
    };
    let lines = |agent: Agent, change: AgentSettings| {
        agent
            .live_lines(&change, None, None)
            .map(|lines| lines.into_iter().map(|(line, _)| line).collect::<Vec<_>>())
    };
    assert_eq!(
        lines(Agent::Claude, settings(Some("sonnet"), Some("high"), None)).unwrap(),
        ["/model sonnet", "/effort high"]
    );
    assert_eq!(
        lines(
            Agent::Codex,
            settings(Some("gpt-6"), Some("high"), Some(Permissions::Auto))
        )
        .unwrap(),
        [
            "/model gpt-6 --reasoning=high",
            "/permissions :workspace --approval-policy=on-request --reviewer=auto_review"
        ],
        "Codex's Auto is its own reviewer of what it asks for"
    );
    assert_eq!(
        lines(
            Agent::Codex,
            settings(None, Some("low"), Some(Permissions::Ask))
        )
        .unwrap(),
        [
            "/model --reasoning=low",
            "/permissions :read-only --approval-policy=on-request --reviewer=user"
        ]
    );
    assert_eq!(
        lines(
            Agent::Copilot,
            settings(Some("gpt-6"), None, Some(Permissions::Unrestricted))
        )
        .unwrap(),
        ["/model gpt-6", "/permissions allow-all"]
    );
    assert_eq!(
        lines(Agent::Cursor, settings(None, None, Some(Permissions::Ask))).unwrap(),
        ["/run-everything off"]
    );
    assert_eq!(
        lines(
            Agent::Antigravity,
            settings(Some("gemini-4-hydrogen"), Some("xhigh"), None)
        )
        .unwrap(),
        ["/model gemini-4-hydrogen", "/effort xhigh"]
    );
    for (agent, change, what) in [
        (
            Agent::Claude,
            settings(None, None, Some(Permissions::Ask)),
            "permissions",
        ),
        (
            Agent::Codex,
            settings(None, None, Some(Permissions::Unrestricted)),
            "permissions",
        ),
        (Agent::Opencode, settings(Some("big"), None, None), "model"),
        (
            Agent::Antigravity,
            settings(None, None, Some(Permissions::Ask)),
            "permissions",
        ),
    ] {
        let label = agent.label();
        assert_eq!(
            lines(agent, change).unwrap_err(),
            format!(
                "{label} can't change its {what} while it runs. Choose it when you start {label}."
            )
        );
    }
    assert!(
        lines(
            Agent::Claude,
            AgentSettings {
                output: Some(Output::Quiet),
                ..AgentSettings::default()
            }
        )
        .is_err()
    );
    assert!(
        lines(Agent::Claude, settings(Some("opus\r/exit"), None, None)).is_err(),
        "a value is one word, so it types no other command"
    );
    let in_chat = |permissions, running| {
        Agent::Antigravity
            .live_lines(
                &settings(None, None, Some(permissions)),
                Some(crate::terminal::TerminalFace::Chat),
                running,
            )
            .map(|lines| lines.into_iter().map(|(line, _)| line).collect::<Vec<_>>())
    };
    assert_eq!(in_chat(Permissions::Auto, None).unwrap(), ["/mode auto"]);
    assert_eq!(
        in_chat(Permissions::Ask, Some(Permissions::Auto)).unwrap(),
        ["/mode default"]
    );
    assert!(
        in_chat(Permissions::Unrestricted, None).is_err(),
        "only a new start of its server turns its checks off"
    );
    assert!(
        in_chat(Permissions::Ask, Some(Permissions::Unrestricted)).is_err(),
        "no mode turns back on the checks that its server started without"
    );
}

#[test]
fn agent_management_commands_work_on_other_computers() {
    let id = uuid::Uuid::now_v7();
    for raw in [
        format!(r#"{{"type":"provider.agentUpdates","requestId":"{id}","force":true}}"#),
        format!(r#"{{"type":"provider.installAgent","requestId":"{id}","agent":"antigravity"}}"#),
        format!(r#"{{"type":"provider.updateAgent","requestId":"{id}","agent":"claude"}}"#),
        format!(r#"{{"type":"provider.agentTasks","requestId":"{id}","after":3}}"#),
    ] {
        let command: crate::Command = serde_json::from_str(&raw).expect("valid command");
        command.validate().expect("validates");
        assert!(
            command.runs_on_other_computers(),
            "{raw} must be allowed over owner-only remote host calls"
        );
    }
}
