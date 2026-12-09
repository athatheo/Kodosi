use std::fs;
use std::path::Path;

use super::*;
#[cfg(unix)]
use super::{accounts, models, shell::Facts, usage};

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
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let root = kodosi_os::fs::canonicalize(dir.path()).unwrap();
        let (data, home, programs) = (root.join("data"), root.join("home"), root.join("programs"));
        for folder in [&data, &home, &programs] {
            fs::create_dir_all(folder).unwrap();
        }
        let started = root.join("started");
        let executable = |path: &Path, text: String| {
            fs::write(path, text).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        };
        executable(
            &programs.join("agy"),
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n[ \"$1\" = models ] && printf '{}'\nexit 0\n",
                started.display(),
                r"gemini-4-neon-low  Gemini 4 Neon (Low)\ngemini-4-neon-high  Gemini 4 Neon (High)\n"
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
async fn passive_plan_and_model_reads_start_no_antigravity_cli() {
    let agy = FakeAntigravity::new();
    let readings = usage::Readings::default();
    let shown = |account: Option<&str>, read_at_ms, resets_at_ms| PlanReading {
        agent: Agent::Antigravity,
        account: account.map(str::to_owned),
        read_at_ms,
        limits: vec![UsageLimit {
            hours: None,
            scope: Some("gemini-weekly".to_owned()),
            model: None,
            used: 6,
            level: UsageLevel::Normal,
            resets_at_ms,
        }],
    };
    let later = Some(u64::MAX);
    let ana = shown(Some("ana@example.com"), 7, later);

    assert!(usage_shown(&agy, &readings, &[]).await.is_empty());
    assert_eq!(
        usage_shown(&agy, &readings, std::slice::from_ref(&ana)).await,
        [AccountUsage {
            agent: Agent::Antigravity,
            account: "agy".to_owned(),
            limits: ana.limits.clone(),
            read_at_ms: 7,
        }]
    );
    assert!(
        usage_shown(
            &agy,
            &readings,
            &[ana.clone(), shown(Some("sam@example.com"), 8, later)]
        )
        .await
        .is_empty(),
        "sessions signed in to different accounts show no one's plan as the other's"
    );
    assert!(
        usage_shown(
            &agy,
            &readings,
            &[shown(Some("ana@example.com"), 7, Some(1))]
        )
        .await
        .is_empty(),
        "a reading from before its limit reset shows nothing"
    );
    assert_eq!(
        usage_shown(&agy, &readings, &[ana, shown(None, 9, later)]).await[0].read_at_ms,
        7,
        "an unnamed ACP reading must not replace a known native account's quota"
    );
    assert_eq!(
        usage_shown(&agy, &readings, &[shown(None, 9, later)]).await[0].read_at_ms,
        9,
        "an ACP-only session can still show its own reading"
    );
    assert_eq!(
        agy.starts(),
        "",
        "Antigravity CLI opens the browser to sign in when it runs without a sign-in"
    );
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
                limit.used,
                limit.resets_at_ms.is_some()
            ))
            .collect::<Vec<_>>(),
        [(Some("gemini-weekly"), 6, true)]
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
fn parses_cli_versions_and_never_suggests_downgrading_prereleases() {
    assert_eq!(
        manage::parse_version(Agent::Claude, "2.1.337 (Claude Code)\n").as_deref(),
        Some("2.1.337")
    );
    assert_eq!(
        manage::parse_version(Agent::Codex, "codex-cli 0.173.0\n").as_deref(),
        Some("0.173.0")
    );
    assert_eq!(
        manage::parse_version(Agent::Codex, "rust-v0.174.0").as_deref(),
        Some("0.174.0")
    );
    assert_eq!(
        manage::parse_version(
            Agent::Copilot,
            "GitHub Copilot CLI 1.0.122-1.\nRun 'copilot update' to check for updates.\n"
        )
        .as_deref(),
        Some("1.0.122-1")
    );
    assert_eq!(
        manage::parse_version(Agent::Cursor, "cursor-agent 2026.12.04-3564be9").as_deref(),
        Some("2026.12.04-3564be9")
    );
    assert_eq!(
        manage::parse_version(Agent::Cursor, "© Café — 🚀 2026.12.04-3564be9").as_deref(),
        Some("2026.12.04-3564be9")
    );
    assert_eq!(
        manage::parse_version(Agent::Cursor, "<html>© Captive Portal — offline</html>"),
        None
    );
    assert_eq!(
        manage::parse_version(Agent::Opencode, "v2.4.5").as_deref(),
        Some("2.4.5")
    );
    assert_eq!(
        manage::parse_version(Agent::Antigravity, "1.5.25\n").as_deref(),
        Some("1.5.25")
    );

    assert!(manage::is_newer(Agent::Codex, "0.173.0", "0.174.0"));
    assert!(!manage::is_newer(Agent::Codex, "0.174.0", "0.174.0"));
    assert!(!manage::is_newer(Agent::Codex, "0.174.0", "0.173.0"));
    assert!(
        !manage::is_newer(Agent::Copilot, "1.0.122-1", "1.0.121"),
        "a newer prerelease must never be asked to downgrade to an older stable release"
    );
    assert!(
        manage::is_newer(Agent::Copilot, "1.0.122-1", "1.0.122"),
        "the final release supersedes a prerelease of the same version"
    );
    assert!(!manage::is_newer(Agent::Copilot, "1.0.122", "1.0.122-1"));
    assert!(manage::is_newer(
        Agent::Cursor,
        "2026.12.03-1111111",
        "2026.12.04-3564be9"
    ));
    assert!(!manage::is_newer(
        Agent::Cursor,
        "2026.12.04-3564be9",
        "2026.12.03-1111111"
    ));
    assert!(!manage::is_newer(Agent::Claude, "unknown", "2.1.337"));
}

#[cfg(unix)]
#[test]
fn detects_install_route_and_picks_matching_update_command() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(dir.path()).unwrap();
    let bin = root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    for tool in ["brew", "npm", "pnpm", "curl", "bash"] {
        let path = bin.join(tool);
        fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let facts = Facts {
        path: Some(bin.clone().into()),
        variables: Vec::new(),
        definitions: Vec::new(),
    };

    assert_eq!(
        manage::detect_route(Path::new("/opt/homebrew/Caskroom/codex/0.173.0/codex")),
        manage::InstallRoute::HomebrewCask
    );
    assert_eq!(
        manage::detect_route(Path::new(
            "/home/linuxbrew/.linuxbrew/Cellar/codex/0.173.0/bin/codex"
        )),
        manage::InstallRoute::HomebrewFormula
    );
    assert_eq!(
        manage::detect_route(Path::new(
            "/usr/local/lib/node_modules/@openai/codex/bin/codex"
        )),
        manage::InstallRoute::Npm
    );
    assert_eq!(
        manage::detect_route(Path::new(r"C:\Users\me\AppData\Roaming\npm\opencode.cmd")),
        manage::InstallRoute::Npm
    );
    assert_eq!(
        manage::detect_route(Path::new("/Users/me/Library/pnpm/codex")),
        manage::InstallRoute::Pnpm
    );
    assert_eq!(
        manage::detect_route(Path::new("/Users/me/.bun/bin/claude")),
        manage::InstallRoute::Bun
    );
    assert_eq!(
        manage::detect_route(Path::new("/Users/me/.local/share/claude/versions/2.1.337")),
        manage::InstallRoute::Native
    );

    let cask_codex = root.join("Caskroom").join("codex").join("codex");
    fs::create_dir_all(cask_codex.parent().unwrap()).unwrap();
    fs::write(&cask_codex, "").unwrap();
    let spec = manage::update_spec(Agent::Codex, &root, &facts, &cask_codex, Some("0.173.0"))
        .expect("brew cask spec");
    assert_eq!(spec.program, bin.join("brew").as_os_str());
    assert_eq!(spec.args, ["upgrade", "--cask", "codex"]);

    let formula_codex = root.join("Cellar").join("codex").join("codex");
    fs::create_dir_all(formula_codex.parent().unwrap()).unwrap();
    fs::write(&formula_codex, "").unwrap();
    let spec = manage::update_spec(Agent::Codex, &root, &facts, &formula_codex, Some("0.173.0"))
        .expect("brew formula spec");
    assert_eq!(spec.program, bin.join("brew").as_os_str());
    assert_eq!(spec.args, ["upgrade", "codex"]);

    let cask_copilot = root.join("Caskroom").join("copilot-cli").join("copilot");
    fs::create_dir_all(cask_copilot.parent().unwrap()).unwrap();
    fs::write(&cask_copilot, "").unwrap();
    let spec = manage::update_spec(
        Agent::Copilot,
        &root,
        &facts,
        &cask_copilot,
        Some("1.0.121"),
    )
    .expect("copilot self-update");
    assert_eq!(spec.program, cask_copilot.as_os_str());
    assert_eq!(spec.args, ["update"]);

    let npm_opencode = root
        .join("node_modules")
        .join("opencode-ai")
        .join("opencode");
    fs::create_dir_all(npm_opencode.parent().unwrap()).unwrap();
    fs::write(&npm_opencode, "").unwrap();
    let v1 = manage::update_spec(
        Agent::Opencode,
        &root,
        &facts,
        &npm_opencode,
        Some("1.19.6"),
    )
    .expect("v1 npm");
    assert_eq!(v1.args, ["install", "-g", "opencode-ai@latest"]);
    let v2 = manage::update_spec(Agent::Opencode, &root, &facts, &npm_opencode, Some("2.4.5"))
        .expect("v2 npm");
    assert_eq!(v2.args, ["install", "-g", "@opencode/cli@latest"]);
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
