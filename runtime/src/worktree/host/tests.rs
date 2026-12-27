use super::*;

const COMMIT: [&str; 6] = [
    "-c",
    "user.name=Test",
    "-c",
    "user.email=test@example.invalid",
    "commit",
    "--quiet",
];

async fn commit(folder: &Path) {
    git(folder, &["add", "--all"]).await.unwrap();
    let arguments = [&COMMIT[..], &["--allow-empty", "-m", "Work"]].concat();
    git(folder, &arguments).await.unwrap();
}

async fn repository() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Project");
    std::fs::create_dir(&folder).unwrap();
    git(&folder, &["init", "--quiet", "--initial-branch=main"])
        .await
        .unwrap();
    commit(&folder).await;
    let folder = kodosi_os::fs::canonicalize(&folder).unwrap();
    (root, folder)
}

#[tokio::test]
async fn a_new_branch_takes_no_folder_and_no_branch_that_is_there() {
    let (root, folder) = repository().await;
    let inside = folder.join("src");
    std::fs::create_dir(&inside).unwrap();
    let worktree = create(&inside, "fix/login", None).await.unwrap();
    assert_eq!(worktree.path, folder.with_file_name("Project-fix-login"));
    assert_eq!(main_repository(&worktree.path), Some(folder.clone()));
    let metadata = git_directory(&worktree.path).unwrap();
    assert!(metadata.starts_with(folder.join(".git/worktrees")));
    // A copy of the marker must not grant a watch on another checkout.
    let other = root.path().join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::copy(worktree.path.join(".git"), other.join(".git")).unwrap();
    assert!(git_directory(&other).is_none());
    for (branch, refused) in [
        (
            "fix/login",
            "The folder Project-fix-login is there already. Use another branch name.",
        ),
        (
            "main",
            "The branch main is there already. Use another name.",
        ),
    ] {
        let error = create(&folder, branch, None).await.unwrap_err();
        assert_eq!(error.to_string(), refused);
    }
    for branch in ["-bad", "a..b", "x.lock"] {
        assert!(create(&folder, branch, None).await.is_err(), "{branch}");
    }
    commit(&worktree.path).await;
    let second = create(&worktree.path, "second", Some(root.path()))
        .await
        .unwrap();
    let head = async |folder: &Path| git(folder, &["rev-parse", "HEAD"]).await.unwrap();
    assert_eq!(head(&second.path).await, head(&worktree.path).await);
}

#[tokio::test]
async fn an_unchanged_branch_goes_away_and_a_branch_with_work_stays() {
    let (_root, folder) = repository().await;
    let unchanged = create(&folder, "trial", None).await.unwrap();
    remove_unchanged(unchanged.clone()).await;
    assert!(!unchanged.path.exists());
    let known = git(&folder, &["rev-parse", "--verify", "--quiet", "trial"]).await;
    assert!(known.is_err());

    std::fs::write(folder.join(".git/info/exclude"), "*.log\n").unwrap();
    for work in ["note.txt", "build.log", "commit", "switch"] {
        let kept = create(&folder, work, None).await.unwrap();
        // The person's own setting hides new files from Git's answer.
        git(&kept.path, &["config", "status.showUntrackedFiles", "no"])
            .await
            .unwrap();
        match work {
            "commit" => commit(&kept.path).await,
            "switch" => drop(
                git(&kept.path, &["checkout", "--quiet", "-b", "other"])
                    .await
                    .unwrap(),
            ),
            file => std::fs::write(kept.path.join(file), "work").unwrap(),
        }
        remove_unchanged(kept.clone()).await;
        assert!(kept.path.exists(), "{work}");
    }
}

#[test]
fn main_repository_ignores_untrusted_or_missing_commondir_targets() {
    let root = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(root.path()).unwrap();
    let (worktree, gitdir) = (root.join("untrusted"), root.join("meta"));
    let main = root.join("main folder");
    for folder in [&worktree, &gitdir, &main.join(".git")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(worktree.join(".git"), "gitdir: ../meta\n").unwrap();
    for (common, expected) in [
        ("../main folder/.git", &main),
        ("../main folder", &worktree),
        ("../missing/.git", &worktree),
        ("", &worktree),
    ] {
        std::fs::write(gitdir.join("commondir"), format!("{common}\n")).unwrap();
        assert_eq!(
            main_repository(&worktree).as_ref(),
            Some(expected),
            "{common}"
        );
    }
}

#[tokio::test]
async fn a_preview_shows_commits_edits_and_new_files_but_nothing_behind_a_link() {
    let (_root, folder) = repository().await;
    std::fs::write(folder.join("app.py"), "one\ntwo\nthree\n").unwrap();
    commit(&folder).await;
    let branch = create(&folder, "fix", None).await.unwrap();
    assert_eq!(branch.inspect(false).await.unwrap().0, None);

    std::fs::write(branch.path.join("app.py"), "one\n2\nthree\nfour\n").unwrap();
    commit(&branch.path).await;
    std::fs::write(branch.path.join("app.py"), "one\n2\nthree\nfour\nfive\n").unwrap();
    std::fs::write(branch.path.join(" test_app.py"), "extra\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hosts", branch.path.join("hosts")).unwrap();

    let (counts, diff) = branch.inspect(true).await.unwrap();
    assert_eq!(counts, branch.inspect(false).await.unwrap().0);
    let changed = WorktreeChanges {
        added: 4,
        removed: 1,
    };
    assert_eq!(counts, Some(changed));
    assert!(diff.contains("+five"));
    assert!(diff.contains("+++ b/ test_app.py\n@@ -0,0 +1,1 @@\n+extra"));
    assert!(!diff.contains("hosts"));
}
