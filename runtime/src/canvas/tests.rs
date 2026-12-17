use std::path::PathBuf;

use base64::Engine as _;

use super::{
    Canvas, CanvasAnswer, CanvasHandle, CanvasKind, CanvasOpen, CanvasRequest, PART_BYTES,
    browser::{self},
    files::{Files, Showing, Stamp, examine_all},
};
use crate::text::Text;

async fn show(files: &mut Files, paths: Vec<PathBuf>, stamp: &Stamp) -> Result<Showing, Text> {
    Ok(files.show(examine_all(paths).await?, stamp).await)
}

#[test]
fn parts_preserve_the_received_prefix_and_obey_both_decoded_size_limits() {
    let standard = base64::engine::general_purpose::STANDARD;
    let mut bytes = vec![3; 9];
    let limit = bytes.len() + PART_BYTES;
    let part = vec![7; PART_BYTES];
    for data in [
        standard.encode(vec![8; PART_BYTES + 1]),
        standard.encode(vec![8; PART_BYTES + 2]),
        standard.encode(vec![8; PART_BYTES + 3]),
        "ZGF0YQ=!".to_owned(),
    ] {
        assert!(super::append_part(&data, &mut bytes, limit + 4).is_err());
        assert_eq!(bytes, [3; 9]);
    }
    let encoded = standard.encode(&part);
    assert!(super::append_part(&encoded, &mut bytes, limit - 1).is_err());
    assert_eq!(bytes, [3; 9]);
    super::append_part(&encoded, &mut bytes, limit).unwrap();
    assert_eq!(&bytes[9..], part);
    assert!(super::append_part("YQ==", &mut bytes, limit).is_err());
    assert_eq!(bytes.len(), limit);
}

#[test]
fn remote_file_keys_obey_the_same_byte_limit_in_requests_and_snapshots() {
    for suffix in ["a", "β", "界", "📂"] {
        for length in super::MOST_KEY - 1..=super::MOST_KEY + 1 {
            let prefix = "a".repeat(length - suffix.len() - 1);
            for (separator, valid) in [('/', length <= super::MOST_KEY), ('\0', false)] {
                let key = format!("{prefix}{separator}{suffix}");
                let mark = Some(CanvasOpen {
                    key: key.clone(),
                    at: 1,
                });
                for (open, change) in [(mark.clone(), None), (None, mark)] {
                    let canvas = Canvas {
                        open,
                        change,
                        ..Canvas::default()
                    };
                    assert_eq!(canvas.is_valid(), valid);
                }
                for request in [
                    CanvasRequest::Read {
                        key: key.clone(),
                        revision: 1,
                        offset: 0,
                    },
                    CanvasRequest::Trash { key: key.clone() },
                    CanvasRequest::Remove {
                        keys: vec!["/a/plan.md".into(), key],
                    },
                ] {
                    assert_eq!(request.is_valid(), valid);
                }
            }
        }
    }
}

#[tokio::test]
async fn a_person_adds_a_file_and_a_taken_name_gets_a_number() {
    let folder = tempfile::tempdir().unwrap();
    let canvas = CanvasHandle::spawn(
        uuid::Uuid::now_v7(),
        folder.path(),
        crate::canvas::CanvasServices::new(
            folder.path(),
            true,
            tokio::sync::watch::channel(None).1,
        ),
    );
    canvas.moved_to(folder.path().to_owned());
    for (number, words) in [
        ("notes.md", b"first".as_slice()),
        ("notes 2.md", b"second".as_slice()),
    ] {
        let file =
            crate::terminal::SentFile::new(bytes::Bytes::from_static(words), "notes.md".to_owned())
                .unwrap();
        let key = canvas.attach(file, false).await.unwrap();
        assert!(key.ends_with(number), "{key}");
        assert_eq!(std::fs::read(folder.path().join(number)).unwrap(), words);
    }
    assert_eq!(
        std::fs::read(folder.path().join("notes.md")).unwrap(),
        b"first"
    );
    let mut names: Vec<_> = canvas
        .current()
        .unwrap()
        .items
        .into_iter()
        .map(|item| item.name)
        .collect();
    names.sort();
    assert_eq!(names, ["notes 2.md", "notes.md"]);
}

#[tokio::test]
async fn the_browser_of_a_session_that_becomes_shared_says_it_keeps_its_own_sign_ins() {
    let folder = tempfile::tempdir().unwrap();
    let canvas = CanvasHandle::spawn(
        uuid::Uuid::now_v7(),
        folder.path(),
        crate::canvas::CanvasServices::new(
            folder.path(),
            true,
            tokio::sync::watch::channel(None).1,
        ),
    );
    let saved = super::SavedCanvas {
        browser: Some("https://example.com".to_owned()),
        ..Default::default()
    };
    canvas.restore(saved.clone(), uuid::Uuid::now_v7());
    assert_eq!(canvas.saved(), saved);
    let mut state = canvas.state();
    let own = |canvas: &Canvas| canvas.browser.as_ref().map(|browser| browser.own_sign_ins);
    state
        .wait_for(|canvas| own(canvas) == Some(false))
        .await
        .unwrap();

    for shared in [true, false] {
        canvas.set_shared(shared);
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            state.wait_for(|canvas| own(canvas) == Some(shared)),
        )
        .await
        .expect("the browser's sign-in profile follows the session")
        .unwrap();
    }
}

#[tokio::test]
async fn a_large_file_comes_in_parts_of_one_revision() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("big.pdf");
    let stamp = Stamp::default();
    let mut files = Files::new(folder.path());
    let mut previous = 0;
    for size in [
        1,
        PART_BYTES - 1,
        PART_BYTES,
        PART_BYTES + 1,
        2 * PART_BYTES,
        2 * PART_BYTES + 10,
    ] {
        let content: Vec<_> = (0..=u8::MAX).cycle().take(size).collect();
        std::fs::write(&path, &content).unwrap();
        show(&mut files, vec![path.clone()], &stamp).await.unwrap();
        let item = &files.items()[0];
        let key = item.key.clone();
        let revision = item.revision;
        assert!(revision > previous);
        assert_eq!(
            files.read(&key, previous, 0, &stamp).await.unwrap(),
            CanvasAnswer::Stale {
                key: key.clone(),
                revision
            }
        );
        previous = revision;
        let mut offset = 0;
        for expected in content.chunks(PART_BYTES) {
            let CanvasAnswer::Part {
                total,
                data,
                kind,
                offset: at,
                revision: version,
                ..
            } = files.read(&key, revision, offset, &stamp).await.unwrap()
            else {
                panic!("expected a part at {offset}");
            };
            assert_eq!(kind, CanvasKind::Pdf);
            assert_eq!((version, at, total), (revision, offset, size as u64));
            assert_eq!(
                base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .unwrap(),
                expected
            );
            offset += expected.len() as u64;
        }
        assert!(files.read(&key, revision, offset, &stamp).await.is_err());
    }
}

#[tokio::test]
async fn interleaving_files_cannot_splice_different_versions_of_one_page() {
    let folder = tempfile::tempdir().unwrap();
    let page = folder.path().join("report.html");
    let other = folder.path().join("other.html");
    std::fs::write(&page, vec![b'a'; PART_BYTES + 1]).unwrap();
    std::fs::write(&other, b"other").unwrap();
    let stamp = Stamp::default();
    let mut files = Files::new(folder.path());
    show(&mut files, vec![page.clone(), other], &stamp)
        .await
        .unwrap();
    let items = files.items();
    let (a, b) = (&items[1], &items[0]);
    let read = async |files: &mut Files, item: &super::CanvasItem, offset| {
        files
            .read(&item.key, item.revision, offset, &stamp)
            .await
            .unwrap()
    };
    assert!(matches!(
        read(&mut files, a, 0).await,
        CanvasAnswer::Part { .. }
    ));
    read(&mut files, b, 0).await;
    assert!(matches!(
        read(&mut files, a, PART_BYTES as u64).await,
        CanvasAnswer::Part { .. }
    ));
    read(&mut files, b, 0).await;
    std::fs::write(page, vec![b'b'; PART_BYTES + 2]).unwrap();
    let CanvasAnswer::Stale { revision, .. } = read(&mut files, a, PART_BYTES as u64).await else {
        panic!("an edited page needs a fresh read");
    };
    assert!(revision > a.revision);
    let current = &files.items()[1];
    assert_eq!(current.revision, revision);
    assert_eq!(current.bytes, (PART_BYTES + 2) as u64);
    assert!(files.check(&stamp).await.changed.is_empty());
    let CanvasAnswer::Part { data, .. } = read(&mut files, current, 0).await else {
        panic!("expected the new page");
    };
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap(),
        vec![b'b'; PART_BYTES]
    );
}

#[tokio::test]
async fn reopening_the_canvas_keeps_the_first_page_of_a_show_without_reordering_tabs() {
    let folder = tempfile::tempdir().unwrap();
    let first = folder.path().join("one.html");
    let second = folder.path().join("two.html");
    std::fs::write(&first, b"one").unwrap();
    std::fs::write(&second, b"two").unwrap();
    let stamp = Stamp::default();
    let mut files = Files::new(folder.path());
    show(&mut files, vec![first, second], &stamp).await.unwrap();
    let (paths, preferred) = files.saved();
    let mut reopened = Files::new(folder.path());
    reopened.restore(paths, preferred, &stamp).await;
    let items = reopened.items();
    assert_eq!(items[0].name, "two.html");
    assert_eq!(items[1].name, "one.html");
    assert!(items[1].changed > items[0].changed);
}

#[tokio::test]
async fn a_restored_canvas_recovers_the_latest_temporary_html_until_the_original_returns() {
    let folder = tempfile::tempdir().unwrap();
    let page = folder.path().join("report.html");
    let other = folder.path().join("old.html");
    std::fs::write(&other, b"older").unwrap();
    std::fs::write(&page, b"first").unwrap();
    let stamp = Stamp::default();
    let mut files = Files::new(folder.path());
    show(&mut files, vec![other, page.clone()], &stamp)
        .await
        .unwrap();
    std::fs::write(&page, b"edited").unwrap();
    files.check(&stamp).await;
    let (paths, preferred) = files.saved();
    drop(files);
    std::fs::remove_file(&page).unwrap();

    let stamp = Stamp::default();
    let mut restored = Files::new(folder.path());
    restored.restore(paths.clone(), preferred, &stamp).await;
    let read = async |files: &mut Files, item: &super::CanvasItem| {
        let CanvasAnswer::Part { data, .. } = files
            .read(&item.key, item.revision, 0, &stamp)
            .await
            .unwrap()
        else {
            panic!("expected the page");
        };
        super::BASE64.decode(data).unwrap()
    };
    let item = restored
        .items()
        .into_iter()
        .max_by_key(|item| item.changed)
        .unwrap();
    assert_eq!(item.name, "report.html");
    assert_eq!(item.key, paths[0]);
    assert_eq!(
        std::fs::read(item.recovered_path.as_ref().unwrap()).unwrap(),
        b"edited"
    );
    assert_eq!(restored.saved().0, paths);
    assert_eq!(read(&mut restored, &item).await, b"edited");
    assert!(!page.exists());
    std::fs::write(&page, b"newest").unwrap();
    let changed = restored.check(&stamp).await;
    let current = &restored.items()[0];
    assert_eq!(changed.changed, [item.key]);
    assert!(current.recovered_path.is_none());
    assert!(current.revision > item.revision);
    assert_eq!(read(&mut restored, current).await, b"newest");
}

#[tokio::test]
async fn a_temporary_page_belongs_only_to_the_canvas_that_kept_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.html");
    let first = folder.path().join("first");
    let second = folder.path().join("second");
    let stamp = Stamp::default();
    let mut files = Files::new(&first);
    std::fs::write(&path, b"private").unwrap();
    show(&mut files, vec![path.clone()], &stamp).await.unwrap();
    let key = files.items()[0].key.clone();
    std::fs::remove_file(&path).unwrap();
    let mut other = Files::new(&second);
    other.restore(vec![key.clone()], None, &stamp).await;
    assert!(other.items()[0].missing);

    files.remove(std::slice::from_ref(&key)).await;
    let mut restored = Files::new(&first);
    restored.restore(vec![key], None, &stamp).await;
    assert!(restored.items()[0].missing);
}

#[tokio::test]
async fn restoration_removes_copies_left_by_an_interrupted_save() {
    let folder = tempfile::tempdir().unwrap();
    let pages = folder.path().join("pages");
    let path = folder.path().join("report.html");
    std::fs::write(&path, b"only on the first canvas").unwrap();
    let stamp = Stamp::default();
    let mut files = Files::new(&pages);
    show(&mut files, vec![path.clone()], &stamp).await.unwrap();
    let (paths, preferred) = files.saved();
    std::fs::remove_file(path).unwrap();
    let mut restored = Files::new(&pages);
    restored.restore(Vec::new(), None, &stamp).await;
    restored.restore(paths, preferred, &stamp).await;
    assert!(restored.items()[0].missing);
}

#[tokio::test]
async fn a_new_read_retries_a_failed_save_even_if_the_page_has_not_changed() {
    let folder = tempfile::tempdir().unwrap();
    let pages = folder.path().join("pages");
    let path = folder.path().join("report.html");
    std::fs::write(&path, b"report").unwrap();
    std::fs::write(&pages, b"occupied").unwrap();
    let mut files = Files::new(&pages);
    let stamp = Stamp::default();
    show(&mut files, vec![path.clone()], &stamp).await.unwrap();
    let item = &files.items()[0];
    files
        .read(&item.key, item.revision, 0, &stamp)
        .await
        .unwrap();
    std::fs::remove_file(&pages).unwrap();
    let other = folder.path().join("other.txt");
    std::fs::write(&other, b"other").unwrap();
    show(&mut files, vec![other], &stamp).await.unwrap();
    let other = &files.items()[0];
    files
        .read(&other.key, other.revision, 0, &stamp)
        .await
        .unwrap();
    files
        .read(&item.key, item.revision, 0, &stamp)
        .await
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let (paths, preferred) = files.saved();
    let mut restored = Files::new(&pages);
    restored.restore(paths, preferred, &stamp).await;
    let restored = &restored.items()[1];
    assert_eq!(restored.key, item.key);
    assert_eq!(
        std::fs::read(restored.recovered_path.as_ref().unwrap()).unwrap(),
        b"report"
    );
}

#[tokio::test]
async fn a_file_that_returns_with_unchanged_metadata_becomes_readable_again() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.html");
    let away = folder.path().join("away.html");
    std::fs::write(&path, b"report").unwrap();
    let mut files = Files::new(folder.path());
    let stamp = Stamp::default();
    show(&mut files, vec![path.clone()], &stamp).await.unwrap();
    let before = &files.items()[0];
    std::fs::rename(&path, &away).unwrap();
    files.check(&stamp).await;
    assert!(files.items()[0].missing);
    std::fs::rename(away, path).unwrap();
    let checked = files.check(&stamp).await;
    let item = &files.items()[0];
    assert_eq!(checked.changed, [item.key.clone()]);
    assert!(!item.missing && item.revision > before.revision);
    assert!(matches!(
        files
            .read(&item.key, item.revision, 0, &stamp)
            .await
            .unwrap(),
        CanvasAnswer::Part { .. }
    ));
}

#[test]
fn the_browser_keeps_its_session_and_hides_what_an_agent_types() {
    let refused = |arguments: &[&str]| {
        browser::refused(
            &arguments
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
        .map(str::to_owned)
    };
    for flag in [
        "--session",
        "--profile",
        "-p",
        "--restore",
        "--restore-save",
        "--engine",
        "--cdp",
        "--capabilities",
        "--max-sessions",
        "--config",
    ] {
        let joined = format!("{flag}=x");
        let measured = browser::box_arguments(&joined);
        assert!(browser::refused(&measured).is_none());
        assert_eq!(measured.last().unwrap().trim_start(), joined);
        for arguments in [
            &[flag, "x", "open"][..],
            &["open", flag, "x"],
            &[&joined, "open"],
            &["open", &joined],
        ] {
            assert!(refused(arguments).is_some(), "{arguments:?}");
        }
    }
    for arguments in [
        &["-px", "open"][..],
        &["connect", "9222"],
        &["--cdp", "9222", "snapshot"],
        &["--cdp=9222", "--help"],
        &["install"],
        &["close", "--all"],
        &["--timeout", "1000", "close", "--all"],
        &["--timeout", "1000", "close", "-a"],
        &["--quiet", "true", "close", "--all"],
        &["--observe", "false", "close", "--all"],
        &["--smooth-scrolling", "true", "connect", "9222"],
        &["--observe", "plugins", "add", "some-plugin"],
        &["poppy", "join", "https://example.com"],
        &["--capture", "example", "connect", "9222"],
    ] {
        assert!(refused(arguments).is_some(), "{arguments:?}");
    }
    assert!(!browser::answers_alone(&[
        "--cdp=9222".to_owned(),
        "--help".to_owned(),
    ]));
    assert!(!browser::answers_alone(&["--cdp=9222".to_owned()]));
    assert!(browser::answers_alone(&[]));
    assert!(browser::answers_alone(&["--help".to_owned()]));
    for arguments in [
        &["open", "https://example.com"][..],
        &["snapshot", "-i", "--json"],
        &["--observe", "click", "@e3"],
        &["fill", "@e3", "--all"],
        &["fill", "@e3", "dashboard"],
        &["fill", "@e3", "install"],
        &["skills", "get", "--all"],
        &["close"],
    ] {
        assert_eq!(refused(arguments), None, "{arguments:?}");
    }
    let words = |arguments: &[&str]| {
        browser::BrowserCommand::parse(
            &arguments
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
        .words()
    };
    assert_eq!(
        words(&["open", "https://example.com"]),
        "open https://example.com"
    );
    assert_eq!(
        words(&[
            "--headers",
            "{\"Authorization\":\"Bearer secret\"}",
            "open",
            "https://example.com"
        ]),
        "open https://example.com"
    );
    for command in [
        "fill", "type", "keyboard", "eval", "press", "key", "keydown", "keyup", "cookies",
        "storage", "auth", "batch",
    ] {
        assert_eq!(words(&[command, "@e3", "secret"]), command);
        assert_eq!(
            words(&["--timeout", "5000", command, "@e3", "secret"]),
            command
        );
    }
    assert_eq!(
        words(&["--observe", "true", "fill", "@e3", "secret"]),
        "fill"
    );
    assert_eq!(words(&["click", "@e2", "--new-tab"]), "click @e2");
    assert_eq!(
        words(&["--json", "false", "click", "--button", "left", "--", "@e2"]),
        "click @e2"
    );
    assert_eq!(
        words(&[
            "open",
            "https://user:pass@example.com/token?code=secret#key"
        ]),
        "open https://example.com"
    );
    assert_eq!(words(&["click", "[value=private]"]), "click");
    let flag_only_args = ["--json".to_owned()];
    let flag_only = browser::BrowserCommand::parse(&flag_only_args);
    assert!(flag_only.words().is_empty());
    assert!(flag_only.doing.is_none());
    let find_named_args =
        ["find", "role", "button", "--name", "Submit", "click"].map(ToOwned::to_owned);
    let find_named = browser::BrowserCommand::parse(&find_named_args);
    assert_eq!(
        find_named.doing.map(|(kind, _)| kind),
        Some(super::BrowserDoingKind::Click)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_long_answer_of_agent_browser_is_cut_at_a_character_and_still_ends() {
    let mut command = tokio::process::Command::new("sh");
    command
        .args([
            "-c",
            "yes 'a\u{1D11E}' | head -c 3000000 && printf problem >&2 && exit 3",
        ])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let run = browser::finished(command, std::time::Duration::from_secs(20))
        .await
        .unwrap();
    assert_eq!(run.code, 3);
    assert!(run.output.ends_with("\n…"));
    assert!(run.output.len() <= browser::MOST_OUTPUT + "\n…".len());
    assert!(!run.output.contains(char::REPLACEMENT_CHARACTER));
}

#[tokio::test]
async fn reading_a_changed_text_document_keeps_text_view_even_when_html_wrapper_exceeds_512_kib() {
    let folder = tempfile::tempdir().unwrap();
    let json_path = folder.path().join("data.json");
    // HTML-escaping `<` expands 1 byte to 4 bytes (`&lt;`), so raw < 512 KiB becomes > 512 KiB HTML.
    let initial = format!("\"{}\"", "<".repeat(200 * 1024));
    let updated = format!("\"{}\"", ">".repeat(200 * 1024));
    assert!(updated.len() < 512 * 1024);
    std::fs::write(&json_path, &initial).unwrap();

    let stamp = Stamp::default();
    let mut files = Files::new(folder.path());
    show(&mut files, vec![json_path.clone()], &stamp)
        .await
        .unwrap();
    let item = files.items().remove(0);
    assert_eq!(item.view, Some(super::DocumentView::Text));
    assert!(matches!(
        files
            .read(&item.key, item.revision, 0, &stamp)
            .await
            .unwrap(),
        CanvasAnswer::Part { .. }
    ));

    // Modify file with same byte length and wait/re-read without check() to trigger digest recovery.
    std::fs::write(&json_path, &updated).unwrap();
    let other_path = folder.path().join("other.txt");
    std::fs::write(&other_path, b"evict snapshot").unwrap();
    show(&mut files, vec![other_path], &stamp).await.unwrap();
    let other = files
        .items()
        .into_iter()
        .find(|listed| listed.name == "other.txt")
        .unwrap();
    assert!(matches!(
        files
            .read(&other.key, other.revision, 0, &stamp)
            .await
            .unwrap(),
        CanvasAnswer::Part { .. }
    ));

    let answer = files
        .read(&item.key, item.revision, 0, &stamp)
        .await
        .unwrap();
    assert!(matches!(answer, CanvasAnswer::Stale { .. }));
    let refreshed = files
        .items()
        .into_iter()
        .find(|listed| listed.key == item.key)
        .unwrap();
    assert_eq!(refreshed.view, Some(super::DocumentView::Text));
}
