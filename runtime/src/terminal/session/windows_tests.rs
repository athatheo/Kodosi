use super::*;

async fn runs_start_line(shell: PathBuf, arguments: &[&str], line: &str, output: &[u8]) {
    let root = tempfile::tempdir().expect("temp cwd");
    let (new, _changes) = NewSession::of(shell, arguments, root.path());
    let session = TerminalSession::spawn(new).await.expect("shell");
    let mut subscription = session.subscribe().await.expect("subscribe");
    session
        .start(line.to_owned(), Enter::Prepared)
        .expect("start line");
    session.start_is_prepared().expect("prepared");
    let mut bytes = Vec::new();
    let outcome = tokio::time::timeout(Duration::from_secs(20), async {
        while !bytes.windows(output.len()).any(|window| window == output) {
            let frame = subscription
                .data
                .recv()
                .await
                .expect("terminal data before the output");
            bytes.extend_from_slice(&frame.bytes);
        }
    })
    .await;
    session.close().await.expect("close");
    drop(session);
    assert!(
        outcome.is_ok(),
        "missing {:?}; received {:?}",
        String::from_utf8_lossy(output),
        String::from_utf8_lossy(&bytes)
    );
}

#[tokio::test]
async fn a_screen_that_a_console_starts_with_stays_in_its_history() {
    let cmd = std::env::var_os("ComSpec").map_or_else(|| PathBuf::from("cmd.exe"), PathBuf::from);
    let root = tempfile::tempdir().expect("temp cwd");
    let (mut new, _changes) = NewSession::of(cmd, &[], root.path());
    new.screen = b"before quit\r\n".to_vec();
    let session = TerminalSession::spawn(new).await.expect("shell");
    let mut subscription = session.subscribe().await.expect("subscribe");
    session
        .start("set /a 6*7+1000".to_owned(), Enter::Prepared)
        .expect("start line");
    session.start_is_prepared().expect("prepared");
    let history = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let history = session.read(true).await.expect("history");
            if history.contains("1042") {
                break history;
            }
            subscription.data.recv().await.expect("console output");
        }
    })
    .await;
    let screen = session.read(false).await.expect("screen");
    session.close().await.expect("close");
    drop(session);
    let history = history.expect("cmd output");
    let before = history.find("before quit").expect("saved screen");
    assert!(
        before < history.find("1042").expect("cmd output"),
        "{history}"
    );
    assert!(!screen.contains("before quit"), "{screen}");
}

#[tokio::test]
async fn a_start_line_runs_once_cmd_waits_at_its_prompt() {
    let cmd = std::env::var_os("ComSpec").map_or_else(|| PathBuf::from("cmd.exe"), PathBuf::from);
    runs_start_line(cmd, &[], "set /a 6*7+1000", b"1042").await;
}

#[tokio::test]
async fn a_start_line_runs_once_powershell_waits_at_its_prompt() {
    let powershell = kodosi_os::process::find_executable("pwsh")
        .or_else(|| kodosi_os::process::find_executable("powershell"))
        .expect("PowerShell");
    runs_start_line(
        powershell,
        &["-NoLogo", "-NoProfile"],
        "'it''s ' + (6*7+1000)",
        b"it's 1042",
    )
    .await;
}
