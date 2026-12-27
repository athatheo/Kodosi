use std::fs;
use std::path::Path;

use super::*;
#[cfg(unix)]
use super::{accounts, usage};
use crate::agents::{Agent, AgentsLook, live::AgentSettings};

#[cfg(unix)]
#[tokio::test]
async fn antigravity_runs_for_its_models_only_when_the_person_asks() {
    let root = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(root.path()).unwrap();
    let (agent, shell, started) = (root.join("agy"), root.join("sh"), root.join("started"));
    let write = |path: &Path, text: String| {
        kodosi_os::process::write_program(path, &format!("#!/bin/sh\n{text}\n")).unwrap();
    };
    write(
        &agent,
        format!(
            "echo \"$*\" >> '{}'\necho 'gemini-4-high  Gemini 4 (High)'",
            started.display()
        ),
    );
    write(
        &shell,
        format!(
            r"printf '\036kodosi-agents\npath\t%s\n\036end\n' '{}'",
            root.display()
        ),
    );
    let launcher = Launcher::load(&root, &root, &shell, false);

    let mut look = AgentsLook {
        models: vec![Agent::Antigravity],
        ..AgentsLook::default()
    };
    let models = |look: &AgentsLook| {
        let mut agents = launcher.shown(look, None).agents.into_iter();
        agents
            .find_map(|info| info.models)
            .unwrap_or_default()
            .models
    };
    launcher.read(&look, true, &[]).await;
    assert!(models(&look).is_empty());
    assert!(
        !started.exists(),
        "without a sign-in it opens the browser when it runs"
    );
    look.asked = true;
    launcher.read(&look, true, &[]).await;
    look.asked = false;
    launcher.read(&look, true, &[]).await;
    assert_eq!(models(&look)[0].id, "gemini-4");
    assert_eq!(fs::read_to_string(started).unwrap(), "models\n");
}

#[cfg(unix)]
#[test]
fn sessions_of_different_accounts_show_no_plan_as_the_other_s() {
    let reading = |account: Option<&str>, read_at_ms| PlanReading {
        agent: Agent::Antigravity,
        account: account.map(str::to_owned),
        read_at_ms,
        limits: usage::limit(None, None, 6.0, false, false)
            .into_iter()
            .collect(),
    };
    let shown = |readings: &[PlanReading]| {
        usage::said_by_sessions(Agent::Antigravity, readings).map(|usage| usage.read_at_ms)
    };
    let (ana, sam) = (reading(Some("ana"), 1), reading(Some("sam"), 2));
    assert_eq!(shown(std::slice::from_ref(&ana)), Some(1));
    assert_eq!(shown(&[ana.clone(), sam]), None);
    assert_eq!(shown(&[ana, reading(None, 3)]), Some(1));
}

#[cfg(unix)]
#[test]
fn a_new_account_gets_a_private_empty_folder() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let account = accounts::add(home, Agent::Codex, " Night Shift ", &[]).unwrap();
    assert_eq!(account.name, "night-shift");
    let made = fs::metadata(home.join(".codex-night-shift")).unwrap();
    assert_eq!(made.permissions().mode() & 0o777, 0o700);
    for (agent, name) in [
        (Agent::Codex, "night shift"),
        (Agent::Codex, "../x"),
        (Agent::Cursor, "work"),
    ] {
        assert!(accounts::add(home, agent, name, &[]).is_err(), "{name}");
    }
}

#[test]
fn a_prompt_reaches_the_program_as_one_word_and_types_no_line_break() {
    for prompt in [
        r#"fix "it's" $HOME `id` \ !! ‘ok’ ; exit"#,
        "look at the changes:\n\t- code it's\n\n  cleanups",
    ] {
        for (shell, arguments) in [
            ("/bin/zsh", &["-f", "-c"][..]),
            ("/bin/bash", &["--norc", "--noprofile", "-c"][..]),
            ("/bin/sh", &["-c"][..]),
        ] {
            if !Path::new(shell).exists() || shell == "/bin/sh" && prompt.contains('\n') {
                continue;
            }
            let word = quote(Path::new(shell), &prompt.replace('\n', "\r\n"));
            assert!(!word.contains(['\n', '\r', '\t']), "{word}");
            let output = std::process::Command::new(shell)
                .args(arguments)
                .arg(format!("printf %s {word}"))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&output.stdout), prompt, "{shell}");
        }
    }
    for (shell, text, word) in [
        ("/usr/bin/fish", r"a'b\c", r"'a\'b\\c'"),
        ("/usr/bin/fish", "a\n\tb", r"'a'\n\t'b'"),
        ("pwsh.exe", "it's ‘x’", "'it''s ‘‘x’’'"),
        ("pwsh.exe", "a\nb", "('a'+\"`n\"+'b')"),
        ("cmd.exe", r#"say "hi" \"#, r#""say \"hi\" \\""#),
        ("cmd.exe", "a\n\tb", r#""a  b""#),
        ("nu", "a'#b", "r##'a'#b'##"),
        ("nu", "a\nb", r#"(r#'a'# ++ "\n" ++ r#'b'#)"#),
    ] {
        assert_eq!(quote(Path::new(shell), text), word);
    }
    assert!(!crate::skills::CONTEXT.trim().contains(['"', '%', '\n']));
}

#[test]
fn a_value_of_a_running_agent_types_no_other_command() {
    let change = |model: &str| AgentSettings {
        model: Some(model.to_owned()),
        ..AgentSettings::default()
    };
    for agent in [Agent::Claude, Agent::Codex, Agent::Copilot] {
        let lines = |model| agent.live_lines(&change(model), None, None);
        assert_eq!(lines("gpt-6").unwrap()[0].0, "/model gpt-6");
        for model in ["opus\r/exit", "opus /exit", ""] {
            assert!(lines(model).is_err(), "{model:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn kodosi_adds_its_approval_once_and_keeps_the_others_of_copilot() {
    let root = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(root.path()).unwrap();
    let home = root.join(".copilot");
    let repository = root.join("shop");
    fs::create_dir_all(repository.join(".git")).unwrap();
    fs::create_dir_all(repository.join("src")).unwrap();
    fs::create_dir_all(&home).unwrap();
    let file = home.join("permissions-config.json");
    let others = serde_json::json!({"tool_approvals": [{"kind": "write"}]});
    fs::write(
        &file,
        serde_json::json!({"locations": {"/elsewhere": others}}).to_string(),
    )
    .unwrap();
    for _ in 0..2 {
        known::copilot::extension::allow(&home, &repository.join("src")).unwrap();
    }
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(saved["locations"]["/elsewhere"], others);
    assert_eq!(
        saved["locations"][repository.to_str().unwrap()]["tool_approvals"],
        serde_json::json!([{"kind": "extension-permission-access", "extensionName": "plugin:kodosi:kodosi"}]),
    );
}

#[tokio::test]
async fn kodosi_leaves_no_plugin_in_antigravity_s_folder_when_it_stops() {
    let root = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(root.path()).unwrap();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let target = home.join(".gemini/config/plugins/kodosi");
    let launcher = Launcher::load(&root.join("data"), &home, Path::new("sh"), true);

    launcher.settle_in();
    assert!(!home.join(".gemini").exists());
    launcher.prepare_here(Agent::Antigravity, None, None);
    assert!(target.join("hooks.json").is_file());
    launcher.clear_up();
    assert!(!target.exists());
}

#[tokio::test]
async fn agents_have_the_ide_manual_only_while_this_computer_shows_code() {
    let root = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(root.path()).unwrap();
    let load = || Launcher::load(&root, &root, Path::new("sh"), false);
    let manual = root.join("agents/plugin/skills/kodosi-ide/SKILL.md");

    load().settle_in();
    assert!(!manual.exists());
    load().tell_ide(true);
    load().settle_in();
    assert!(manual.is_file());
    load().tell_ide(false);
    load().settle_in();
    assert!(!manual.exists());
}
