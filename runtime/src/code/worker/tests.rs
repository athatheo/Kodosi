use std::fs;

use super::*;
use crate::canvas::CodeTarget;

#[tokio::test]
async fn saving_preserves_bom_and_crlf_and_rejects_changed_contents() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::new(dir.path().to_owned()).unwrap();
    let path = dir.path().join("fn.ts");
    fs::write(&path, b"\xef\xbb\xbfA\r\nB").unwrap();
    let request = json!({"path":"fn.ts"});
    let read = folder.request(Operation::Read, &request).await.unwrap();
    assert_eq!(read["text"], "A\nB");
    let version = read["version"].as_str().unwrap();
    assert_eq!(folder.document("fn.ts", version).unwrap(), "A\nB");
    let edit = json!({"path":"fn.ts","version":read["version"],"text":"A\nZ"});
    let saved = folder.request(Operation::Save, &edit).await.unwrap();
    assert_eq!(folder.document("fn.ts", version), Err("changed"));
    assert_eq!(fs::read(&path).unwrap(), b"\xef\xbb\xbfA\r\nZ");
    let current = folder.request(Operation::Read, &request).await.unwrap();
    assert_eq!(saved["version"], current["version"]);
    let unchanged = json!({"path":"fn.ts","knownVersion":current["version"]});
    assert_eq!(
        folder.request(Operation::Read, &unchanged).await.unwrap(),
        json!({"unchanged":true,"version":saved["version"],"editable":true})
    );
    // The file mode can change without a new content version. Root can write 0444.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        assert_eq!(
            folder.request(Operation::Read, &unchanged).await.unwrap(),
            json!({"unchanged":true,"version":saved["version"],"editable":kodosi_os::fs::can_write(&path)})
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    }
    assert_eq!(
        folder.request(Operation::Save, &edit).await,
        Err("changed".into())
    );
    let reviewed = folder.diff_version("fn.ts", false).await.unwrap();
    fs::rename(&path, dir.path().join("orig.ts")).unwrap();
    fs::write(&path, b"\xef\xbb\xbfA\r\nZ").unwrap();
    let version = saved["version"].as_str().unwrap();
    assert_eq!(folder.read("fn.ts", None).unwrap()["version"], version);
    assert_ne!(folder.diff_version("fn.ts", false).await.unwrap(), reviewed);
    folder.save("fn.ts", version, "other").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"\xef\xbb\xbfother");
    fs::remove_file(&path).unwrap();
    assert_eq!(folder.save("fn.ts", version, "first"), Err("missing"));
    assert!(!path.exists());
    fs::write(&path, "agent edit").unwrap();
    let changed = folder.request(Operation::Read, &unchanged).await.unwrap();
    assert_eq!(changed["text"], "agent edit");
    assert_ne!(changed["version"], version);
    assert_eq!(folder.save("fn.ts", version, "draft"), Err("changed"));
    assert_eq!(fs::read(path).unwrap(), b"agent edit");
}

#[test]
fn the_checkout_boundary_survives_path_aliases_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("checkout");
    fs::create_dir(&workspace).unwrap();
    let folder = Folder::new(workspace.clone()).unwrap();
    fs::write(dir.path().join("private"), "outside").unwrap();
    for path in [
        "../private",
        "/private",
        "..\\private",
        "src/../../private",
        ".GIT/config",
        "x:y",
    ] {
        assert!(folder.snapshot(path).is_err());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path(), workspace.join("escape")).unwrap();
        assert!(folder.snapshot("escape/private").is_err());
        assert!(folder.list("escape").is_err());
    }
}

async fn repository(dir: &tempfile::TempDir) -> Folder {
    let folder = Folder::new(dir.path().to_owned()).unwrap();
    let git = |args| crate::git::run(&folder.root, args);
    git(&["init", "--quiet", "--template=", "--initial-branch=main"])
        .await
        .unwrap();
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgSign", "false"),
        ("core.hooksPath", ".git/empty-hooks"),
    ] {
        crate::git::run(&folder.root, &["config", "--local", key, value])
            .await
            .unwrap();
    }
    folder
}

#[tokio::test]
async fn code_pointers_send_only_versioned_utf16_offsets_for_one_exact_match() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::new(dir.path().to_owned()).unwrap();
    let file = folder.root.join("message.txt");
    let contents = "\u{feff}try again 🚩\r\n📌 try again 🚩\r\naaa\r\n";
    fs::write(&file, contents).unwrap();
    let mut target: CodeTarget = serde_json::from_value(json!({
        "root":folder.root,"kind":"open"
    }))
    .unwrap();
    assert!(target.valid());
    prepare_reveal(&mut target, None).await.unwrap();
    target.path = Some("message.txt".into());
    assert!(!target.valid());
    target.kind = "file".into();
    for query in ["", "not present", "aa", "try again 🚩", "🚩\r\n📌"] {
        assert!(prepare_reveal(&mut target, Some(query)).await.is_err());
    }
    target.from = Some(2);
    target.to = Some(3);
    prepare_reveal(&mut target, Some("try again 🚩"))
        .await
        .unwrap();
    assert!(target.valid());
    let wire = json!(target);
    assert!(!wire.to_string().contains("try again"));
    assert_eq!(wire["from"], 2);
    assert_eq!(wire["to"], 2);
    assert_eq!(wire["startColumn"], 3);
    assert_eq!(wire["endColumn"], 15);
    assert_eq!(
        wire["version"],
        folder.read("message.txt", None).unwrap()["version"]
    );
    assert_eq!(fs::read_to_string(file).unwrap(), contents);
    target.end_column = None;
    assert!(!target.valid());
}

#[tokio::test]
async fn a_code_reveal_pins_the_requested_side_and_only_points_inside_the_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let folder = repository(&dir).await;
    let path = "agent [1].ts";
    let file = folder.root.join(path);
    fs::write(&file, "first\r\nsecond\r\n").unwrap();
    let mut target: CodeTarget = serde_json::from_value(json!({
        "root":folder.root,"kind":"file","path":path,"from":1,"to":2
    }))
    .unwrap();
    prepare_reveal(&mut target, None).await.unwrap();
    let original = folder.read(path, None).unwrap()["version"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(target.version.as_ref(), Some(&original));
    target.to = Some(5000);
    assert!(prepare_reveal(&mut target, None).await.is_err());

    target.kind = "diff".to_owned();
    target.to = Some(2);
    let original = folder.diff_version(path, false).await.unwrap();
    prepare_reveal(&mut target, None).await.unwrap();
    assert_eq!(target.version.as_ref(), Some(&original));
    target.side = Some("old".to_owned());
    assert!(prepare_reveal(&mut target, None).await.is_err());

    let git = |args| crate::git::run(&folder.root, args);
    git(&["add", "--all"]).await.unwrap();
    target.side = Some("new".to_owned());
    target.from = None;
    target.to = None;
    assert!(prepare_reveal(&mut target, None).await.is_err());
    target.staged = true;
    prepare_reveal(&mut target, None).await.unwrap();
    assert_eq!(
        target.version,
        Some(folder.diff_version(path, true).await.unwrap())
    );
    git(&["commit", "-m", "first"]).await.unwrap();
    assert!(prepare_reveal(&mut target, None).await.is_err());

    target.kind = "commit".to_owned();
    target.commit = Some(git(&["rev-parse", "HEAD"]).await.unwrap());
    target.staged = false;
    target.from = Some(2);
    target.to = Some(2);
    prepare_reveal(&mut target, None).await.unwrap();
    assert!(target.version.is_none());
    target.side = Some("old".to_owned());
    assert!(prepare_reveal(&mut target, None).await.is_err());
}

#[tokio::test]
async fn stage_uses_one_literal_path_and_commit_requires_the_reviewed_index() {
    let dir = tempfile::tempdir().unwrap();
    let folder = repository(&dir).await;
    let git = |args| crate::git::run(&folder.root, args);
    let path = "agent [1].ts";
    let target = dir.path().join(path);
    fs::write(&target, "old").unwrap();
    fs::write(dir.path().join("agent 1.ts"), "keep").unwrap();
    let initial = folder.status().await.unwrap();
    let index = initial["index"].as_str().unwrap();
    let preview = folder.diff(path, false, None, None).await.unwrap();
    assert!(preview["patch"].as_str().unwrap().contains("+old"));
    let known = preview["version"].as_str();
    assert_eq!(
        folder.diff(path, false, None, known).await.unwrap(),
        json!({"unchanged":true,"version":known})
    );
    fs::write(&target, "new").unwrap();
    assert_eq!(
        folder.stage(path, index, preview["version"].as_str()).await,
        Err("changed".into())
    );
    let preview = folder.diff(path, false, None, None).await.unwrap();
    let staged = folder
        .stage(path, index, preview["version"].as_str())
        .await
        .unwrap();
    assert_eq!(git(&["ls-files"]).await.unwrap(), path);
    git(&["add", "--", "agent 1.ts"]).await.unwrap();
    assert_eq!(
        folder
            .commit_staged(staged["index"].as_str().unwrap(), "first")
            .await,
        Err("changed".into())
    );
    let ready = folder.status().await.unwrap();
    let removed = folder
        .stage("agent 1.ts", ready["index"].as_str().unwrap(), None)
        .await
        .unwrap();
    let committed = folder
        .commit_staged(removed["index"].as_str().unwrap(), "first")
        .await
        .unwrap();
    assert_eq!(
        folder
            .commit_staged(removed["index"].as_str().unwrap(), "first")
            .await,
        Err("changed".into())
    );
    let head = committed["head"].as_str().unwrap();
    let history = folder.history(0, head).await.unwrap();
    assert_eq!(history["commits"][0]["subject"], "first");
    let detail = folder.commit(head).await.unwrap();
    assert_eq!(detail["files"], json!([{"path":path,"status":"A"}]));
    let patch = folder.diff(path, false, Some(head), None).await.unwrap();
    assert!(patch["patch"].as_str().unwrap().contains("+new"));
    assert_eq!(folder.read(path, None).unwrap()["text"], "new");
    fs::remove_file(&target).unwrap();
    let deletion = folder.diff(path, false, None, None).await.unwrap();
    let staged = folder
        .stage(
            path,
            committed["index"].as_str().unwrap(),
            deletion["version"].as_str(),
        )
        .await
        .unwrap();
    folder
        .stage(path, staged["index"].as_str().unwrap(), None)
        .await
        .unwrap();
    assert!(!target.exists());
    assert_eq!(git(&["ls-files"]).await.unwrap(), path);
}

#[tokio::test]
async fn reconnecting_to_an_identical_checkout_invalidates_both_write_tokens() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let first = Folder::new(a.path().to_owned()).unwrap();
    let second = Folder::new(b.path().to_owned()).unwrap();
    let file = "index.ts";
    fs::write(first.root.join(file), "old").unwrap();
    fs::hard_link(first.root.join(file), second.root.join(file)).unwrap();
    for checkout in [&first, &second] {
        crate::git::run(
            &checkout.root,
            &["init", "--quiet", "--template=", "--initial-branch=main"],
        )
        .await
        .unwrap();
        crate::git::run(&checkout.root, &["add", "--", file])
            .await
            .unwrap();
    }
    let status = first.status().await.unwrap();
    let version = first.read(file, None).unwrap()["version"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(second.save(file, &version, "replace"), Err("changed"));
    assert_eq!(
        second
            .commit_staged(status["index"].as_str().unwrap(), "wrong checkout")
            .await,
        Err("changed".into())
    );
    assert_eq!(fs::read(second.root.join(file)).unwrap(), b"old");
}

#[cfg(unix)]
#[tokio::test]
async fn a_commit_hook_can_restore_unstaged_edits_and_report_failure() {
    let dir = tempfile::tempdir().unwrap();
    let folder = repository(&dir).await;
    let git = |args| crate::git::run(&folder.root, args);
    let file = dir.path().join("notes");
    fs::write(&file, "original\n").unwrap();
    git(&["add", "notes"]).await.unwrap();
    git(&["commit", "-m", "original"]).await.unwrap();
    fs::write(&file, "unstaged\n").unwrap();
    fs::write(dir.path().join("change"), "staged").unwrap();
    git(&["add", "change"]).await.unwrap();
    let ready = folder.status().await.unwrap();
    let hooks = dir.path().join(".git/empty-hooks");
    fs::create_dir(&hooks).unwrap();
    kodosi_os::process::write_program(
        &hooks.join("pre-commit"),
        r#"#!/bin/sh
set -eu
git stash push --keep-index --quiet
grep -qx original notes
printf '%81920s' x >&2
git stash pop --quiet
printf '\033[31mhooks rejected this change\033[0m\n' >&2
exit 1
"#,
    )
    .unwrap();
    let result = folder
        .commit_staged(ready["index"].as_str().unwrap(), "reject")
        .await
        .unwrap_err();
    assert_eq!(result.code, "git");
    assert!(
        result.detail.ends_with("hooks rejected this change"),
        "{}",
        result.detail
    );
    assert!(result.detail.len() <= 4096);
    assert_eq!(fs::read_to_string(file).unwrap(), "unstaged\n");
    assert_eq!(git(&["stash", "list"]).await.unwrap(), "");
    assert_eq!(git(&["rev-parse", "HEAD"]).await.unwrap(), ready["head"]);
}

#[tokio::test]
async fn conflicts_block_committing_but_allow_staging_resolutions() {
    let dir = tempfile::tempdir().unwrap();
    let folder = repository(&dir).await;
    let git = |args| crate::git::run(&folder.root, args);
    let path = "merge.ts";
    let target = dir.path().join(path);
    fs::write(&target, "base").unwrap();
    git(&["add", "merge.ts"]).await.unwrap();
    git(&["commit", "-m", "base"]).await.unwrap();
    git(&["checkout", "-b", "topic"]).await.unwrap();
    fs::write(&target, "topic").unwrap();
    git(&["commit", "-am", "topic"]).await.unwrap();
    git(&["checkout", "main"]).await.unwrap();
    fs::write(&target, "main").unwrap();
    git(&["commit", "-am", "main"]).await.unwrap();
    assert!(git(&["merge", "--no-edit", "topic"]).await.is_err());
    let unresolved = folder.status().await.unwrap();
    assert_eq!(unresolved["truncated"], false);
    assert_eq!(unresolved["files"][0]["unstaged"], "U");
    assert_eq!(
        folder
            .commit_staged(unresolved["index"].as_str().unwrap(), "conflict")
            .await,
        Err("conflict".into())
    );
    fs::write(&target, "resolved").unwrap();
    let version = folder.diff_version(path, false).await.unwrap();
    let staged = folder
        .stage(path, unresolved["index"].as_str().unwrap(), Some(&version))
        .await
        .unwrap();
    assert_eq!(staged["files"][0]["staged"], "M");
    let staged_version = folder.diff_version(path, true).await.unwrap();
    fs::write(&target, "unrelated edit").unwrap();
    assert_ne!(folder.diff_version(path, false).await.unwrap(), version);
    assert_eq!(
        folder.diff_version(path, true).await.unwrap(),
        staged_version
    );
}
