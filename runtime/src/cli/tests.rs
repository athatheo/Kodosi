use super::*;

#[tokio::test]
async fn desktop_capture_requires_explicit_json_in_either_position() {
    for command in [
        "kodosi --json desktop inspect --image",
        "kodosi desktop inspect --image --json",
    ] {
        let args = Arguments::try_parse_from(command.split_whitespace()).unwrap();
        assert!(args.json);
        assert!(matches!(
            args.command,
            Action::Desktop(desktop::Action::Inspect { image: true, .. })
        ));
    }
    let plain = Arguments::try_parse_from(["kodosi", "desktop", "inspect", "--image"]).unwrap();
    assert!(matches!(dispatch(plain).await, Err(Error::Invalid(_))));
    assert!(
        Arguments::try_parse_from(
            "kodosi --json desktop inspect --image --find Save".split_whitespace()
        )
        .is_err()
    );
}

#[test]
fn dosi_can_inspect_devices_but_cannot_approve_one_or_change_identity() {
    let permitted = |command: &str| {
        let args = Arguments::try_parse_from(command.split_whitespace()).unwrap();
        !guarded(&args.command)
    };
    assert!(permitted("kodosi --json devices list"));
    for command in [
        "kodosi devices approve 1234",
        "kodosi devices recover",
        "kodosi devices reset",
        "kodosi friends trust robin",
        "kodosi friends verify robin invite",
        "kodosi auth delete-account",
    ] {
        assert!(!permitted(command), "{command}");
    }
}

#[tokio::test]
async fn live_replacement_check_and_reread_see_the_same_revision() {
    use crate::canvas::CanvasAnswer;
    use crate::documents::{DocumentAction, DocumentHost, parse};
    use documents::Viewer;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("release notes.txt");
    std::fs::write(&path, "first\nold label\nlast").unwrap();
    let file = path.to_str().unwrap();
    let host = DocumentHost::new(root.path());
    let viewer = Viewer {
        id: "editor".into(),
        name: "Editor".into(),
        can_edit: true,
    };
    let run = async |args: &[&str]| {
        let DocumentAction::Edit(command) =
            parse(args.iter().map(ToString::to_string).collect()).unwrap()
        else {
            unreachable!()
        };
        let answer = host.run(&viewer, command).await;
        let CanvasAnswer::Text { text, code } = answer else {
            unreachable!()
        };
        assert_eq!(code, 0, "{text}");
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let base = run(&["read", file]).await["rev"].as_u64().unwrap();
    let edit = run(&[
        "apply",
        file,
        "--base",
        &base.to_string(),
        "--ops",
        r#"[{"op":"replaceText","find":"old label","with":"new label"}]"#,
    ])
    .await;
    let check = run(&["check", file]).await;
    let read = run(&["read", file]).await;
    assert!(edit["rev"].as_u64().unwrap() > base);
    assert_eq!(check["rev"], edit["rev"]);
    assert_eq!(read["rev"], edit["rev"]);
    assert_eq!(
        read["content"]["lines"],
        json!([
            {"line":1,"text":"first"},{"line":2,"text":"new label"},{"line":3,"text":"last"}
        ])
    );
    host.close().await;
}

#[test]
fn cli_and_provider_plugins_deliver_the_same_skill_bodies() {
    let notes = tempfile::tempdir().unwrap();
    let notes = kodosi_os::fs::canonicalize(notes.path()).unwrap();
    crate::agents::write_notes(&notes).unwrap();
    for (command, name) in [
        ("kodosi skill", "kodosi"),
        ("kodosi skill canvas", "kodosi-canvas"),
        ("kodosi skill desktop", "kodosi-desktop"),
        ("kodosi skill documents", "kodosi-documents"),
        ("kodosi skill meeting", "kodosi-call-notes"),
        ("kodosi skill drawing", "kodosi-drawing"),
    ] {
        let args = Arguments::try_parse_from(command.split_whitespace()).unwrap();
        let text = skill(&args.command).unwrap();
        let (header, body) = text
            .strip_prefix("---\n")
            .unwrap()
            .split_once("\n---\n")
            .unwrap();
        let meta: Value = serde_yaml::from_str(header).unwrap();
        assert_eq!(meta["name"], name);
        assert!(!body.trim().is_empty(), "{name}");
        for dir in ["plugin", "cursor", "antigravity"] {
            let path = notes.join(dir).join("skills").join(name).join("SKILL.md");
            assert_eq!(std::fs::read_to_string(path).unwrap(), text, "{dir}/{name}");
        }
    }
    let pencil = Arguments::try_parse_from(["kodosi", "skill", "pencil"]).unwrap();
    let module = skill(&pencil.command).unwrap();
    for dir in ["plugin", "cursor", "antigravity"] {
        let path = notes
            .join(dir)
            .join("skills/kodosi-drawing/assets/pencil.ts");
        assert_eq!(std::fs::read_to_string(path).unwrap(), module);
    }
}
