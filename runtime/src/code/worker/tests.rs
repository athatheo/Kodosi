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
    assert_eq!(folder.request(&mut languages, &edit).await, Err("changed"));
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

#[tokio::test]
async fn stage_uses_one_literal_path_and_commit_requires_the_reviewed_index() {
    let dir = tempfile::tempdir().unwrap();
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
        Err("changed")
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
        Err("changed")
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
