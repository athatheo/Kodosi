use std::path::PathBuf;

use base64::Engine as _;

use super::{
    BrowserAct, BrowserHighlight, BrowserState, Canvas, CanvasAnswer, CanvasBrowser, CanvasHandle,
    CanvasKind, CanvasOpen, CanvasRequest, MOST_ITEMS, PART_BYTES,
    browser::{self, Browser, Places, Session},
    engine::BrowserHost,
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

fn file(name: &str, bytes: &'static [u8]) -> crate::terminal::SentFile {
    crate::terminal::SentFile::new(bytes::Bytes::from_static(bytes), name.to_owned()).unwrap()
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
    for number in ["notes.md", "notes 2.md"] {
        let key = canvas
            .attach(file("notes.md", b"# Hello"), false)
            .await
            .unwrap();
        assert!(key.ends_with(number), "{key}");
        assert_eq!(
            std::fs::read(folder.path().join(number)).unwrap(),
            b"# Hello"
        );
    }
    let items = canvas.current().unwrap().items;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].name, "notes 2.md");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
}

#[tokio::test]
async fn a_file_of_no_kind_goes_only_to_a_page_that_asked_for_it() {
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
    let kind = canvas
        .attach(file("a.zip", b"PK"), false)
        .await
        .unwrap_err();
    assert!(kind.to_string().contains("The canvas shows"), "{kind}");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    let key = canvas.attach(file("a.zip", b"PK"), true).await.unwrap();
    assert_eq!(std::fs::read(&key).unwrap(), b"PK");
    assert!(
        canvas
            .current()
            .is_none_or(|canvas| canvas.items.is_empty())
    );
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

#[cfg(unix)]
#[tokio::test]
async fn a_restored_screen_comes_back_once_this_computer_can_share_it() {
    let folder = tempfile::tempdir().unwrap();
    let services = crate::canvas::CanvasServices::new(
        folder.path(),
        true,
        tokio::sync::watch::channel(None).1,
    );
    let screen = services.screen.clone();
    let canvas = CanvasHandle::spawn(uuid::Uuid::now_v7(), folder.path(), services);
    canvas.restore(Vec::new(), None, true, uuid::Uuid::now_v7());
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !canvas.holds_screen() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the canvas keeps the screen for its next start");
    assert!(canvas.state().borrow().screen.is_none());

    screen.found(true);
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        canvas.state().wait_for(|canvas| canvas.screen.is_some()),
    )
    .await
    .expect("the screen shows again")
    .unwrap();
}

#[tokio::test]
async fn a_file_that_comes_back_gets_a_new_revision_with_its_new_content() {
    let folder = tempfile::tempdir().unwrap();
    let report = folder.path().join("report.md");
    std::fs::write(&report, "# Old report").unwrap();
    let stamp = Stamp::default();
    let mut files = Files::default();
    let newest = async |files: &mut Files| {
        let item = files.items()[0].clone();
        let CanvasAnswer::Part { data, .. } =
            files.read(&item.key, item.revision, 0).await.unwrap()
        else {
            panic!("expected a part");
        };
        let page = base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap();
        (item.revision, String::from_utf8(page).unwrap())
    };
    show(&mut files, vec![report.clone()], &stamp)
        .await
        .unwrap();
    let key = files.items()[0].key.clone();
    let (first, page) = newest(&mut files).await;
    assert!(page.contains("Old report"), "{page}");

    for number in 0..MOST_ITEMS {
        let other = folder.path().join(format!("{number}.txt"));
        std::fs::write(&other, "x").unwrap();
        show(&mut files, vec![other], &stamp).await.unwrap();
    }
    assert!(!files.contains(&key));
    std::fs::write(&report, "# New report").unwrap();
    show(&mut files, vec![report.clone()], &stamp)
        .await
        .unwrap();
    let (second, page) = newest(&mut files).await;
    assert!(second > first);
    assert!(page.contains("New report"), "{page}");

    assert_eq!(files.remove(std::slice::from_ref(&key)), 1);
    show(&mut files, vec![report], &stamp).await.unwrap();
    assert!(files.items()[0].revision > second);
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
        } = files.read(&key, 1, offset).await.unwrap()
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
    assert!(files.read(&key, 1, offset).await.is_err());
    assert_eq!(
        files.read(&key, 7, 0).await.unwrap(),
        CanvasAnswer::Stale { key, revision: 1 }
    );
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
        &["connect", "9222"],
        &["--cdp", "9222", "snapshot"],
        &["install"],
        &["close", "--all"],
    ] {
        assert!(refused(arguments).is_some(), "{arguments:?}");
    }
    for arguments in [
        &["open", "https://example.com"][..],
        &["snapshot", "-i", "--json"],
        &["fill", "@e3", "--all"],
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
    assert_eq!(words(&["fill", "@e3", "secret"]), "fill");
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

#[tokio::test]
async fn a_browser_ends_at_once_while_kodosi_browser_comes() {
    let folder = tempfile::tempdir().unwrap();
    let host = BrowserHost::new(folder.path(), true);
    let Some(download) = host.hold_downloads().await else {
        return;
    };
    let browser = Browser::start(
        Session {
            id: uuid::Uuid::now_v7(),
            folder: tokio::sync::watch::channel(folder.path().to_owned()).1,
            shared: tokio::sync::watch::channel(false).1,
            show: Box::new(|_| {}),
            last_tab_closed: Box::new(|_| {}),
            restarted: Box::new(|_| {}),
            focus: Box::new(|| {}),
        },
        Places::of(folder.path(), browser::agent_browser()),
        host,
        Stamp::default(),
    );
    let mut state = browser.state();
    let waking = tokio::spawn({
        let browser = std::sync::Arc::clone(&browser);
        async move { browser.act(BrowserAct::Wake).await }
    });
    state
        .wait_for(|state| state.state == BrowserState::Starting)
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), browser.end())
        .await
        .expect("the browser ended while Kodosi Browser came");
    waking.abort();
    assert!(waking.await.unwrap_err().is_cancelled());
    drop(download);
}

#[test]
fn browser_highlight_classifies_commands_offsets_iframes_and_clamps_bounds() {
    let words = |arguments: &[&str]| {
        arguments
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    assert!(browser::is_highlight(&words(&["highlight", "@e2"])));
    assert!(browser::is_highlight(&words(&[
        "--json",
        "highlight",
        "#save"
    ])));
    assert!(!browser::is_highlight(&words(&[
        "open",
        "https://example.com"
    ])));

    assert!(browser::is_acting(&words(&["click", "@e2"])));
    assert!(browser::is_acting(&words(&[
        "find", "role", "button", "click", "--name", "Submit"
    ])));
    assert!(browser::is_acting(&words(&[
        "find",
        "label",
        "Email",
        "fill",
        "ana@example.com"
    ])));
    assert!(browser::is_acting(&words(&[
        "find", "nth", "2", ".item", "click"
    ])));
    assert!(!browser::is_acting(&words(&[
        "find", "text", "Hello", "text"
    ])));
    assert!(!browser::is_acting(&words(&["snapshot", "-i"])));
    assert!(!browser::is_acting(&words(&["tab"])));
    assert!(browser::is_acting(&words(&[
        "tab",
        "new",
        "https://example.com"
    ])));

    assert_eq!(
        browser::parse_frame_offset(
            r#"{"success":true,"data":{"result":{"x":40,"y":120,"crossOrigin":false}}}"#
        ),
        browser::FrameOffset::Offset(40.0, 120.0)
    );
    assert_eq!(
        browser::parse_frame_offset(
            r#"{"success":true,"data":{"result":{"x":0,"y":0,"crossOrigin":true}}}"#
        ),
        browser::FrameOffset::CrossOrigin
    );

    assert_eq!(
        browser::bounds(
            r#"{"data":{"x":10.4,"y":20.6,"width":100.2,"height":32.1}}"#,
            40.0,
            120.0,
            1280,
            720
        ),
        Some((50, 140, 101, 33))
    );
    assert_eq!(
        browser::bounds(
            r#"{"data":{"x":-20,"y":700,"width":80,"height":50}}"#,
            0.0,
            0.0,
            1280,
            720
        ),
        Some((0, 700, 60, 20))
    );
    assert_eq!(
        browser::bounds(
            r#"{"data":{"x":1300,"y":10,"width":40,"height":20}}"#,
            0.0,
            0.0,
            1280,
            720
        ),
        None
    );
    assert_eq!(
        browser::bounds(
            r#"{"data":{"x":10,"y":10,"width":0,"height":20}}"#,
            0.0,
            0.0,
            1280,
            720
        ),
        None
    );

    let mut browser = CanvasBrowser {
        state: BrowserState::Awake,
        changed: 1,
        tabs: Vec::new(),
        width: 1280,
        height: 720,
        getting: None,
        doing: None,
        highlight: Some(BrowserHighlight {
            agent: "Claude".to_owned(),
            x: 10,
            y: 20,
            width: 100,
            height: 32,
            at: 1,
        }),
        last: None,
        problem: None,
        own_sign_ins: false,
    };
    assert!(browser.is_valid());
    browser.highlight.as_mut().unwrap().agent.clear();
    assert!(!browser.is_valid());
    browser.highlight.as_mut().unwrap().agent = "Claude".to_owned();
    browser.highlight.as_mut().unwrap().width = 0;
    assert!(!browser.is_valid());
}

#[tokio::test(start_paused = true)]
async fn browser_highlight_timer_waits_for_a_viewer_within_the_maximum() {
    use std::time::Duration;
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;

    let closed = CancellationToken::new();

    // Already watched: expires at 30 s.
    let (_tx, mut watched) = tokio::sync::watch::channel(true);
    let start = Instant::now();
    assert!(browser::highlight_wait(&closed, &mut watched).await);
    assert_eq!(start.elapsed(), Duration::from_secs(30));

    // Never watched: hits 60 s hard cap.
    let (_tx, mut watched) = tokio::sync::watch::channel(false);
    let start = Instant::now();
    assert!(browser::highlight_wait(&closed, &mut watched).await);
    assert_eq!(start.elapsed(), Duration::from_secs(60));

    // Watched at 15 s: stays 30 s more -> expires at 45 s.
    let (tx, mut watched) = tokio::sync::watch::channel(false);
    let start = Instant::now();
    let seen_later = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        tx.send_replace(true);
    });
    assert!(browser::highlight_wait(&closed, &mut watched).await);
    seen_later.await.unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(45));

    // Watched at 45 s: still capped at 60 s total.
    let (tx, mut watched) = tokio::sync::watch::channel(false);
    let start = Instant::now();
    let seen_late = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(45)).await;
        tx.send_replace(true);
    });
    assert!(browser::highlight_wait(&closed, &mut watched).await);
    seen_late.await.unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(60));

    // Cancelled early: returns false immediately.
    let (_tx, mut watched) = tokio::sync::watch::channel(false);
    closed.cancel();
    assert!(!browser::highlight_wait(&closed, &mut watched).await);
}
