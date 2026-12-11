use serde_json::json;

use super::*;

const SETTINGS_OF_COPILOT: &str = r#"{
  "showReasoning": true,
  "model": "claude-opus-5.5",
  "footer": {
    "showQuota": false,
    "showBranch": true
  },
  "banner": "always",
  "allowedUrls": [
    "github.com"
  ]
}
"#;

fn account() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("settings.json");
    std::fs::write(&settings, SETTINGS_OF_COPILOT).unwrap();
    (folder, settings)
}

fn text(settings: &Path) -> String {
    std::fs::read_to_string(settings).unwrap()
}

fn value(settings: &Path) -> Value {
    serde_json::from_str(&text(settings)).unwrap()
}

#[test]
fn a_quiet_copilot_leaves_its_settings_as_they_were() {
    let root = tempfile::tempdir().unwrap();
    let (_folder, settings) = account();
    let quiet = QuietSettings::load(root.path());
    let terminal = Uuid::now_v7();

    quiet.hold(terminal, &settings);
    assert_eq!(
        value(&settings),
        json!({
            "showReasoning": false,
            "model": "claude-opus-5.5",
            "footer": {"showQuota": false, "showBranch": true},
            "banner": "never",
            "allowedUrls": ["github.com"],
            "showTimestamps": false,
            "showToolDurations": false,
        })
    );
    quiet.release(terminal);
    assert_eq!(text(&settings), SETTINGS_OF_COPILOT);

    let new_account = tempfile::tempdir().unwrap();
    let created = new_account.path().join("settings.json");
    quiet.hold(terminal, &created);
    assert_eq!(
        value(&created),
        json!({
            "showReasoning": false,
            "showTimestamps": false,
            "showToolDurations": false,
            "banner": "never",
        })
    );
    quiet.release(terminal);
    assert!(!created.exists());
}

#[test]
fn the_last_copilot_restores_only_unchanged_settings_in_any_exit_order() {
    let [a, b, c] = [Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()];
    for [first, second, last] in [
        [a, b, c],
        [a, c, b],
        [b, a, c],
        [b, c, a],
        [c, a, b],
        [c, b, a],
    ] {
        for restart in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let (_folder, settings) = account();
            let quiet = QuietSettings::load(root.path());
            for id in [a, b, c] {
                quiet.hold(id, &settings);
            }
            let mut edited = value(&settings);
            edited["banner"] = json!("once");
            edited["footer"]["showQuota"] = json!(true);
            std::fs::write(&settings, edited.to_string()).unwrap();
            for id in [first, second] {
                quiet.release(id);
                assert_eq!(value(&settings), edited);
            }
            if restart {
                drop(quiet);
                drop(QuietSettings::load(root.path()));
            } else {
                quiet.release(last);
            }
            let mut expected: Value = serde_json::from_str(SETTINGS_OF_COPILOT).unwrap();
            expected["banner"] = json!("once");
            expected["footer"]["showQuota"] = json!(true);
            assert_eq!(value(&settings), expected);
        }
    }
}

#[test]
fn settings_that_are_not_json_stay_as_they_are() {
    let root = tempfile::tempdir().unwrap();
    let (_folder, settings) = account();
    let commented = "{\n  // Ctrl+T shows it\n  \"showReasoning\": true\n}\n";
    std::fs::write(&settings, commented).unwrap();
    let quiet = QuietSettings::load(root.path());
    let terminal = Uuid::now_v7();

    quiet.hold(terminal, &settings);
    assert_eq!(text(&settings), commented);
    quiet.release(terminal);
    assert_eq!(text(&settings), commented);
}

#[test]
fn the_settings_that_an_ended_host_held_go_back_when_kodosi_starts() {
    let root = tempfile::tempdir().unwrap();
    let (_folder, settings) = account();

    QuietSettings::load(root.path()).hold(Uuid::now_v7(), &settings);
    assert_ne!(text(&settings), SETTINGS_OF_COPILOT);
    QuietSettings::load(root.path());
    assert_eq!(text(&settings), SETTINGS_OF_COPILOT);
}

#[test]
fn copilot_stays_as_it_was_when_kodosi_cannot_keep_what_it_would_change() {
    let root = tempfile::tempdir().unwrap();
    let (_folder, settings) = account();
    let quiet = QuietSettings::load(root.path());
    std::fs::create_dir(root.path().join(FILE)).unwrap();

    quiet.hold(Uuid::now_v7(), &settings);

    assert_eq!(text(&settings), SETTINGS_OF_COPILOT);
}

#[cfg(unix)]
#[test]
fn a_quiet_copilot_leaves_its_folder_its_link_and_the_mode_of_its_settings() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let root = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let real = home.path().join("dotfiles-copilot");
    std::fs::create_dir(&real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(real.join(SETTINGS), SETTINGS_OF_COPILOT).unwrap();
    std::fs::set_permissions(real.join(SETTINGS), std::fs::Permissions::from_mode(0o644)).unwrap();
    let linked = home.path().join(".copilot");
    symlink(&real, &linked).unwrap();
    let settings = linked.join(SETTINGS);
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let quiet = QuietSettings::load(root.path());
    let terminal = Uuid::now_v7();

    quiet.hold(terminal, &settings);
    assert_eq!(value(&settings)["banner"], "never");
    assert_eq!((mode(&real), mode(&settings)), (0o755, 0o644));
    assert!(
        std::fs::symlink_metadata(&linked)
            .unwrap()
            .file_type()
            .is_symlink()
    );

    quiet.release(terminal);
    assert_eq!(text(&settings), SETTINGS_OF_COPILOT);
    assert_eq!((mode(&real), mode(&settings)), (0o755, 0o644));
}
