use std::fs;

use super::*;

#[tokio::test]
async fn saving_preserves_bom_and_crlf_and_rejects_replaced_files() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::new(dir.path().to_owned()).unwrap();
    let path = dir.path().join("fn.ts");
    fs::write(&path, b"\xef\xbb\xbfA\r\nB").unwrap();
    let mut languages = Languages::default();
    let request = json!({"op":"read","id":9,"path":"fn.ts"});
    let read = folder.request(&mut languages, &request).await.unwrap();
    assert_eq!(read["text"], "A\nB");
    let edit = json!({"op":"save","id":10,"path":"fn.ts","version":read["version"],"text":"A\nZ"});
    let saved = folder.request(&mut languages, &edit).await.unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"\xef\xbb\xbfA\r\nZ");
    let current = folder.request(&mut languages, &request).await.unwrap();
    assert_eq!(saved["version"], current["version"]);
    assert_eq!(
        folder.request(&mut languages, &edit).await,
        Err("changed".into())
    );
    fs::rename(&path, dir.path().join("orig.ts")).unwrap();
    fs::write(&path, b"\xef\xbb\xbfA\r\nZ").unwrap();
    assert_eq!(
        folder.save("fn.ts", saved["version"].as_str().unwrap(), "other"),
        Err("changed")
    );
    assert_eq!(fs::read(path).unwrap(), b"\xef\xbb\xbfA\r\nZ");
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
async fn stage_uses_one_literal_path_and_commit_requires_the_reviewed_index() {
    let dir = tempfile::tempdir().unwrap();
    let folder = repository(&dir).await;
    let git = |args| crate::git::run(&folder.root, args);
    let path = "agent [1].ts";
    let target = dir.path().join(path);
    fs::write(&target, "old").unwrap();
    fs::write(dir.path().join("agent 1.ts"), "keep").unwrap();
    let initial = folder.status(None).await.unwrap();
    let index = initial["index"].as_str().unwrap();
    let preview = folder.diff(path, false, None, None).await.unwrap();
    assert!(preview["patch"].as_str().unwrap().contains("+old"));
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
    let ready = folder.status(None).await.unwrap();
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
    let history = folder.history(0, Some(head), None).await.unwrap();
    assert_eq!(history["commits"][0]["subject"], "first");
    let detail = folder.commit(head).await.unwrap();
    assert_eq!(detail["files"], json!([{"path":path,"status":"A"}]));
    let patch = folder.diff(path, false, Some(head), None).await.unwrap();
    assert!(patch["patch"].as_str().unwrap().contains("+new"));
    assert_eq!(folder.read(path, Some(head)).await.unwrap()["text"], "new");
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
    let status = first.status(None).await.unwrap();
    let version = first.snapshot(file).unwrap().version;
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
    let ready = folder.status(None).await.unwrap();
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
    let unresolved = folder.status(None).await.unwrap();
    assert_eq!(unresolved["truncated"], false);
    assert_eq!(unresolved["files"][0]["unstaged"], "U");
    assert_eq!(
        folder
            .commit_staged(unresolved["index"].as_str().unwrap(), "conflict")
            .await,
        Err("conflict".into())
    );
    fs::write(&target, "resolved").unwrap();
    let version = folder.file_token(path, false).await.unwrap();
    let staged = folder
        .stage(path, unresolved["index"].as_str().unwrap(), Some(&version))
        .await
        .unwrap();
    assert_eq!(staged["files"][0]["staged"], "M");
    let staged_version = folder.file_token(path, true).await.unwrap();
    fs::write(&target, "unrelated edit").unwrap();
    assert_ne!(folder.file_token(path, false).await.unwrap(), version);
    assert_eq!(folder.file_token(path, true).await.unwrap(), staged_version);
}
