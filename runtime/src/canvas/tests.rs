use std::path::PathBuf;

use base64::Engine as _;

use super::{
    Canvas, CanvasAnswer, CanvasHandle, CanvasKind, CanvasOpen, CanvasRequest, PART_BYTES,
    browser::{self},
    files::{Files, Showing, Stamp, examine_all},
};
use crate::text::Text;

async fn show(files: &mut Files, paths: Vec<PathBuf>, stamp: &Stamp) -> Result<Showing, Text> {
    Ok(files.show(examine_all(paths).await?, stamp))
}

#[test]
fn requests_from_other_computers_have_bounds() {
    let read = |key: String| CanvasRequest::Read {
        key,
        revision: 1,
        offset: 0,
    };
    assert!(read("/a/plan.md".to_owned()).is_valid());
    assert!(!read("a".repeat(2000)).is_valid());
    assert!(!read("/a/\0".to_owned()).is_valid());

    let mark = |key: &str| {
        Some(CanvasOpen {
            key: key.to_owned(),
            at: 1,
        })
    };
    let canvas = |open, change| Canvas {
        open,
        change,
        ..Canvas::default()
    };
    assert!(canvas(mark("/a/plan.md"), mark("/a/plan.md")).is_valid());
    assert!(!canvas(mark(&"a".repeat(2000)), None).is_valid());
    assert!(!canvas(None, mark("/a/\0")).is_valid());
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
    canvas.restore(
        Vec::new(),
        Some("https://example.com".to_owned()),
        false,
        uuid::Uuid::now_v7(),
    );
    let mut state = canvas.state();
    let own = |canvas: &Canvas| canvas.browser.as_ref().map(|browser| browser.own_sign_ins);
    state
        .wait_for(|canvas| own(canvas) == Some(false))
        .await
        .unwrap();

    canvas.set_shared(true);
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        state.wait_for(|canvas| own(canvas) == Some(true)),
    )
    .await
    .expect("the browser says that it keeps its own sign-ins")
    .unwrap();
}

#[tokio::test]
async fn a_large_file_comes_in_parts_of_one_revision() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("big.pdf");
    let content = (0..=u8::MAX)
        .cycle()
        .take(PART_BYTES + 10)
        .collect::<Vec<_>>();
    std::fs::write(&path, &content).unwrap();
    let stamp = Stamp::default();
    let mut files = Files::default();
    show(&mut files, vec![path.clone()], &stamp).await.unwrap();
    let key = files.items()[0].key.clone();
    let mut read = Vec::new();
    let mut offset = 0;
    loop {
        let CanvasAnswer::Part {
            total, data, kind, ..
        } = files.read(&key, 1, offset, &stamp).await.unwrap()
        else {
            panic!("expected a part");
        };
        assert_eq!(kind, CanvasKind::Pdf);
        read.extend(
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap(),
        );
        offset = read.len() as u64;
        if offset == total {
            break;
        }
    }
    assert_eq!(read, content);
    assert!(files.read(&key, 1, offset, &stamp).await.is_err());
    assert_eq!(
        files.read(&key, 7, 0, &stamp).await.unwrap(),
        CanvasAnswer::Stale { key, revision: 1 }
    );
}

#[tokio::test]
async fn interleaving_files_cannot_splice_different_versions_of_one_page() {
    let folder = tempfile::tempdir().unwrap();
    let page = folder.path().join("report.html");
    let other = folder.path().join("other.html");
    std::fs::write(&page, vec![b'a'; PART_BYTES + 1]).unwrap();
    std::fs::write(&other, b"other").unwrap();
    let stamp = Stamp::default();
    let mut files = Files::default();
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
    std::fs::write(page, vec![b'b'; PART_BYTES + 1]).unwrap();
    let CanvasAnswer::Stale { revision, .. } = read(&mut files, a, PART_BYTES as u64).await else {
        panic!("an edited page needs a fresh read");
    };
    assert!(revision > a.revision);
    let current = &files.items()[1];
    assert_eq!(current.revision, revision);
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
async fn a_file_that_returns_with_unchanged_metadata_becomes_readable_again() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.html");
    let away = folder.path().join("away.html");
    std::fs::write(&path, b"report").unwrap();
    let mut files = Files::default();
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
    for arguments in [
        &["--session", "x", "open"][..],
        &["open", "--profile=/x"],
        &["-p=x", "open"],
        &["-px", "open"],
        &["connect", "9222"],
        &["--cdp", "9222", "snapshot"],
        &["--cdp=9222", "--help"],
        &["install"],
        &["close", "--all"],
        &["--timeout", "1000", "close", "--all"],
        &["--timeout", "1000", "close", "-a"],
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
        &["fill", "@e3", "--all"],
        &["fill", "@e3", "dashboard"],
        &["fill", "@e3", "install"],
        &["skills", "get", "--all"],
        &["close"],
    ] {
        assert_eq!(refused(arguments), None, "{arguments:?}");
    }
    let words = |arguments: &[&str]| {
        browser::words(
            &arguments
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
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
    assert_eq!(words(&["fill", "@e3", "secret"]), "fill");
    assert_eq!(
        words(&["--timeout", "5000", "fill", "@e3", "secret"]),
        "fill"
    );
    assert_eq!(words(&["click", "@e2", "--new-tab"]), "click @e2");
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
