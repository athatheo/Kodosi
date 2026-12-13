use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use rusqlite::Connection;

use super::*;

fn id(index: u128) -> String {
    uuid::Uuid::from_u128(index).to_string()
}

fn workspace(home: &Path) -> PathBuf {
    let path = home.join("project");
    fs::create_dir_all(&path).unwrap();
    kodosi_os::fs::canonicalize(&path).unwrap()
}

fn claude_transcript(home: &Path, directory: &Path, index: u128, records: &str) -> PathBuf {
    let project = home
        .join(".claude/projects")
        .join(storage::encoded_claude_directory(directory).unwrap());
    fs::create_dir_all(&project).unwrap();
    let path = project.join(format!("{}.jsonl", id(index)));
    let cwd = serde_json::to_string(directory.to_str().unwrap()).unwrap();
    fs::write(
        &path,
        format!("{{\"type\":\"system\",\"cwd\":{cwd}}}\n{records}"),
    )
    .unwrap();
    path
}

fn copilot_transcript(home: &Path, directory: &Path, index: u128, finished: bool) -> PathBuf {
    let session = home.join(".copilot/session-state").join(id(index));
    fs::create_dir_all(&session).unwrap();
    let path = session.join("events.jsonl");
    let start = serde_json::json!({"type":"session.start","data":{"context":{"cwd":directory}}});
    let ended = if finished {
        "{\"type\":\"session.shutdown\"}\n"
    } else {
        ""
    };
    fs::write(
        &path,
        format!(
            "{start}\n{{\"type\":\"user.message\",\"data\":{{\"content\":\"hello\"}}}}\n{ended}"
        ),
    )
    .unwrap();
    let connection = Connection::open(home.join(".copilot/session-store.db")).unwrap();
    connection.execute_batch("CREATE TABLE IF NOT EXISTS schema_version(version INTEGER); INSERT INTO schema_version SELECT 3 WHERE NOT EXISTS(SELECT 1 FROM schema_version); CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY, cwd TEXT, summary TEXT, created_at TEXT, updated_at TEXT);").unwrap();
    connection
        .execute(
            "INSERT INTO sessions VALUES (?1, ?2, 'Example', '2026-09-11', '2026-09-11')",
            rusqlite::params![id(index), directory.to_str().unwrap()],
        )
        .unwrap();
    path
}

#[test]
fn claude_project_keys_match_claude_code() {
    for (directory, key) in [
        (
            "/Users/first.last/My Project",
            "-Users-first-last-My-Project",
        ),
        (r"C:\Users\first.last\repo_1", "C--Users-first-last-repo-1"),
        ("/srv/caf\u{e9}/\u{1f600}", "-srv-caf----"),
    ] {
        assert_eq!(
            storage::encoded_claude_directory(Path::new(directory)).unwrap(),
            key
        );
    }
}

#[tokio::test]
async fn claude_path_encoding_collision_does_not_authorize_another_directory() {
    let home = tempfile::tempdir().unwrap();
    let first = home.path().join("a-b");
    let second = home.path().join("a/b");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let first = kodosi_os::fs::canonicalize(&first).unwrap();
    let second = kodosi_os::fs::canonicalize(&second).unwrap();
    assert_eq!(
        storage::encoded_claude_directory(&first).unwrap(),
        storage::encoded_claude_directory(&second).unwrap()
    );
    claude_transcript(home.path(), &first, 1, "");
    assert_eq!(
        discover(
            &home.path().join(".claude"),
            Provider::Claude,
            second.to_str().unwrap(),
            None,
            None,
            None
        )
        .await
        .unwrap()
        .items,
        [] as [ConversationRef; 0]
    );
    assert!(
        read(
            &home.path().join(".claude"),
            Provider::Claude,
            second.to_str().unwrap(),
            &id(1),
            None,
            None,
            None
        )
        .await
        .is_err()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn conversation_reader_rejects_symlink_files_and_parent_directories() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let directory = workspace(home.path());
    let path = claude_transcript(home.path(), &directory, 1, "");
    let moved = home.path().join("outside.jsonl");
    fs::rename(&path, &moved).unwrap();
    symlink(&moved, &path).unwrap();
    assert!(
        read(
            &home.path().join(".claude"),
            Provider::Claude,
            directory.to_str().unwrap(),
            &id(1),
            None,
            None,
            None
        )
        .await
        .is_err()
    );
    fs::remove_file(&path).unwrap();
    let project = path.parent().unwrap();
    let outside_directory = home.path().join("outside");
    fs::rename(project, &outside_directory).unwrap();
    fs::rename(&moved, outside_directory.join(path.file_name().unwrap())).unwrap();
    symlink(&outside_directory, project).unwrap();
    assert!(
        read(
            &home.path().join(".claude"),
            Provider::Claude,
            directory.to_str().unwrap(),
            &id(1),
            None,
            None,
            None
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn copilot_catalog_reader_and_resume_are_read_only() {
    let home = tempfile::tempdir().unwrap();
    let directory = workspace(home.path());
    let path = copilot_transcript(home.path(), &directory, 2, true);
    let bytes = fs::read(&path).unwrap();
    let database = home.path().join(".copilot/session-store.db");
    let db = Connection::open(&database).unwrap();
    db.execute_batch("UPDATE schema_version SET version = 8; ALTER TABLE sessions ADD COLUMN host_type TEXT; ALTER TABLE sessions ADD COLUMN repository TEXT; ALTER TABLE sessions ADD COLUMN branch TEXT;").unwrap();
    drop(db);
    let database_bytes = fs::read(&database).unwrap();
    let list = discover(
        &home.path().join(".copilot"),
        Provider::Copilot,
        directory.to_str().unwrap(),
        None,
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(list.items.len(), 1);
    assert_eq!(list.items[0].title.as_deref(), Some("Example"));
    let page = read(
        &home.path().join(".copilot"),
        Provider::Copilot,
        directory.to_str().unwrap(),
        &id(2),
        None,
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(page.entries[0].content, "hello");
    assert_eq!(
        validate_resume(
            &home.path().join(".copilot"),
            Provider::Copilot,
            directory.to_str().unwrap(),
            &id(2)
        )
        .await
        .unwrap(),
        directory
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read(&database).unwrap(), database_bytes);
}

#[test]
fn claude_history_names_the_conversation_not_local_command_output() {
    let home = tempfile::tempdir().unwrap();
    let dir = workspace(home.path());
    let path = claude_transcript(
        home.path(),
        &dir,
        1,
        r#"{"type":"user","message":{"content":"<bash-input>pwd</bash-input>"}}
{"type":"user","message":{"content":"<bash-stdout>Local output</bash-stdout><bash-stderr></bash-stderr>"}}
{"type":"user","message":{"content":"<local-command-caveat>A local command ran.</local-command-caveat>"}}
{"type":"user","message":{"content":"<local-command-stdout>Private command output</local-command-stdout>"}}
{"type":"user","message":{"content":"<command-name>/model</command-name>"}}
{"type":"user","isMeta":true,"message":{"content":"Provider bookkeeping."}}
{"type":"user","message":{"content":[{"type":"text","text":"Count the yellow pears."}]}}
"#,
    );
    let rows = decode::conversation(Provider::Claude, &fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].content, "Count the yellow pears.");
    let title = || {
        let mut file = fs::File::open(&path).unwrap();
        storage::claude_conversation(&mut file, &id(1))
            .unwrap()
            .title
    };
    assert_eq!(title().as_deref(), Some("Count the yellow pears."));

    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({"type":"progress","text":"x".repeat(40_000)})
    )
    .unwrap();
    writeln!(file, r#"{{"type":"ai-title","aiTitle":"Orchard report"}}"#).unwrap();
    assert_eq!(title().as_deref(), Some("Orchard report"));
    writeln!(
        file,
        r#"{{"type":"custom-title","customTitle":"My pear inventory"}}"#
    )
    .unwrap();
    writeln!(file, r#"{{"type":"summary","summary":"A later summary"}}"#).unwrap();
    assert_eq!(title().as_deref(), Some("My pear inventory"));
}

#[tokio::test]
async fn copilot_missing_columns_or_active_session_is_not_resumed() {
    let home = tempfile::tempdir().unwrap();
    let directory = workspace(home.path());
    copilot_transcript(home.path(), &directory, 1, false);
    assert!(
        validate_resume(
            &home.path().join(".copilot"),
            Provider::Copilot,
            directory.to_str().unwrap(),
            &id(1)
        )
        .await
        .unwrap_err()
        .contains("may still be open")
    );
    let db = Connection::open(home.path().join(".copilot/session-store.db")).unwrap();
    db.execute("ALTER TABLE sessions DROP COLUMN cwd", [])
        .unwrap();
    assert!(
        discover(
            &home.path().join(".copilot"),
            Provider::Copilot,
            directory.to_str().unwrap(),
            None,
            None,
            None
        )
        .await
        .unwrap_err()
        .contains("missing required conversation columns")
    );
}

#[tokio::test]
async fn preview_rejects_decoded_response_amplification() {
    let home = tempfile::tempdir().unwrap();
    let directory = workspace(home.path());
    let record = serde_json::json!({
        "type":"assistant",
        "message":{"content":vec![serde_json::json!({"type":"tool_use","name":"x"});30_000]}
    });
    claude_transcript(home.path(), &directory, 1, &record.to_string());
    let result = read(
        &home.path().join(".claude"),
        Provider::Claude,
        directory.to_str().unwrap(),
        &id(1),
        None,
        Some(10),
        Some(1024 * 1024),
    )
    .await;
    assert!(result.unwrap_err().contains("preview byte limit"));
}

#[tokio::test]
async fn active_claude_native_identity_is_not_resumed() {
    let home = tempfile::tempdir().unwrap();
    let directory = workspace(home.path());
    claude_transcript(home.path(), &directory, 1, "");
    assert_eq!(
        validate_resume(
            &home.path().join(".claude"),
            Provider::Claude,
            directory.to_str().unwrap(),
            &id(1)
        )
        .await
        .unwrap(),
        directory
    );
    let sessions = home.path().join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join("active.json"),
        serde_json::to_vec(
            &serde_json::json!({"sessionId":id(1),"cwd":directory,"pid":std::process::id()}),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        validate_resume(
            &home.path().join(".claude"),
            Provider::Claude,
            directory.to_str().unwrap(),
            &id(1)
        )
        .await
        .unwrap_err()
        .contains("may already be open")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn the_claude_conversation_of_a_process_group_comes_from_its_activity_record() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join(".claude");
    let shown = |group| shown_conversation(Agent::Claude, root.clone(), group, None);
    assert_eq!(shown(1).await, None);
    let sessions = root.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let group = kodosi_pty::process_group(std::process::id()).unwrap();
    for (name, record) in [
        (
            "other.json",
            serde_json::json!({"sessionId":id(1),"pid":u32::MAX - 1}),
        ),
        (
            "broken.json",
            serde_json::json!({"sessionId":"not an id","pid":std::process::id()}),
        ),
        (
            "notes.txt",
            serde_json::json!({"sessionId":id(3),"pid":std::process::id()}),
        ),
    ] {
        fs::write(sessions.join(name), record.to_string()).unwrap();
    }
    assert_eq!(shown(group).await, None);
    fs::write(
        sessions.join("shown.json"),
        serde_json::json!({"sessionId":id(2),"pid":std::process::id()}).to_string(),
    )
    .unwrap();
    assert_eq!(shown(group).await, Some(id(2)));
}

#[tokio::test]
async fn copilot_resume_rejects_records_after_an_old_shutdown() {
    let home = tempfile::tempdir().unwrap();
    let directory = workspace(home.path());
    let path = copilot_transcript(home.path(), &directory, 1, true);
    let finished = fs::read_to_string(&path).unwrap();
    for tail in [
        "{\"type\":\"session.start\",\"data\":",
        "{\"type\":\"user.message\",\"data\":{\"content\":\"new work\"}}\n",
    ] {
        fs::write(&path, format!("{finished}{tail}")).unwrap();
        assert!(
            validate_resume(
                &home.path().join(".copilot"),
                Provider::Copilot,
                directory.to_str().unwrap(),
                &id(1)
            )
            .await
            .is_err()
        );
    }
}

#[test]
fn paging_by_any_record_or_byte_boundary_reads_every_message_exactly_once() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let words = ["one", "δύο", "three 🚀", "四"];
    let records =
        words.map(|text| format!("{{\"type\":\"user\",\"message\":{{\"content\":\"{text}\"}}}}\n"));
    let source = records.concat();
    let largest = records.iter().map(String::len).max().unwrap();
    for transcript in [source.as_str(), source.trim_end()] {
        fs::write(file.path(), transcript).unwrap();
        for limit in 1..=words.len() {
            for bytes in largest..=transcript.len() {
                let mut cursor = None;
                let mut seen = Vec::new();
                loop {
                    let page = read::page(
                        file.reopen().unwrap(),
                        Provider::Claude,
                        cursor,
                        Some(limit),
                        Some(bytes),
                    )
                    .unwrap();
                    assert!(page.degraded_reason.is_none());
                    assert!((1..=limit).contains(&page.entries.len()));
                    seen.extend(page.entries.into_iter().rev().map(|entry| entry.content));
                    let Some(next) = page.next_before_byte else {
                        break;
                    };
                    assert!(next < cursor.unwrap_or(transcript.len() as u64));
                    cursor = Some(next);
                }
                assert_eq!(
                    seen,
                    words.into_iter().rev().collect::<Vec<_>>(),
                    "limit {limit}, bytes {bytes}"
                );
            }
        }
        assert_eq!(fs::read_to_string(file.path()).unwrap(), transcript);
    }
}

#[test]
fn huge_transcript_only_reads_a_bounded_window() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut writer = file.reopen().unwrap();
    writer
        .seek(SeekFrom::Start(2 * 1024 * 1024 * 1024))
        .unwrap();
    writer
        .write_all(b"\n{\"type\":\"user\",\"message\":{\"content\":\"tail\"}}\n")
        .unwrap();
    let page = read::page(
        file.reopen().unwrap(),
        Provider::Claude,
        None,
        None,
        Some(1024),
    )
    .unwrap();
    assert_eq!(page.entries[0].content, "tail");
    assert!(page.next_before_byte.is_some());
}

#[test]
fn oversized_record_advances_with_an_explicit_notice() {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), vec![b'x'; 4096]).unwrap();
    let page = read::page(
        file.reopen().unwrap(),
        Provider::Claude,
        None,
        None,
        Some(128),
    )
    .unwrap();
    assert_eq!(page.entries, [] as [ConversationEntry; 0]);
    assert_eq!(page.next_before_byte, Some(4096 - 128));
    assert!(page.degraded_reason.is_some());
    assert!(
        read::page(
            file.reopen().unwrap(),
            Provider::Claude,
            Some(9999),
            None,
            None
        )
        .is_err()
    );
}

#[test]
fn decoders_preserve_native_content_and_bound_tool_summaries() {
    let claude = "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"first\"},{\"type\":\"text\",\"text\":\"second\"}]}}\n{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\",\"name\":\"Bash\",\"input\":{\"command\":\"API_TOKEN=secret curl Bearer hidden\"}}]}}\n";
    let entries = decode::conversation(Provider::Claude, claude).unwrap();
    assert_eq!(entries[0].content, "first\nsecond");
    assert!(!entries[1].content.contains("secret"));
    assert!(!entries[1].content.contains("hidden"));
    let copilot = "{\"type\":\"assistant.message\",\"data\":{\"content\":\"working\",\"toolRequests\":[{\"toolCallId\":\"a\",\"name\":\"bash\",\"arguments\":{\"command\":\"ls\"}}]}}\n{\"type\":\"tool.execution_start\",\"data\":{\"toolCallId\":\"a\",\"toolName\":\"bash\",\"arguments\":{\"command\":\"ls\"}}}\n";
    assert_eq!(
        decode::conversation(Provider::Copilot, copilot)
            .unwrap()
            .len(),
        2
    );
    assert!(decode::conversation(Provider::Claude, "not-json\n").is_err());
    let unicode = serde_json::json!({"type":"tool.execution_start","data":{"toolName":"bash","arguments":{"command":"你".repeat(2000)}}});
    let rows = decode::conversation(Provider::Copilot, &unicode.to_string()).unwrap();
    assert!(rows[0].content.len() <= 1027);
    assert!(rows[0].content.ends_with('…'));
}

#[test]
fn a_conversation_that_a_job_of_the_background_runs_is_held_there_and_not_by_a_terminal() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join(".claude");
    let sessions = root.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let record = |name: &str, conversation: u128, kind: &str, pid: u32| {
        fs::write(
            sessions.join(name),
            serde_json::json!({"sessionId":id(conversation),"kind":kind,"pid":pid}).to_string(),
        )
        .unwrap();
    };
    record("job.json", 1, "bg", std::process::id());
    record("terminal.json", 2, "interactive", std::process::id());
    record("ended.json", 3, "bg", u32::MAX - 1);
    assert!(resume::claude_job(&root, &id(1)));
    assert!(!resume::claude_job(&root, &id(2)));
    assert!(!resume::claude_job(&root, &id(3)));
}

#[test]
fn copilot_history_skips_unreadable_titles_of_removed_transcripts() {
    let home = tempfile::tempdir().unwrap();
    let directory = workspace(home.path());
    let root = home.path().join(".copilot");
    let removed = copilot_transcript(home.path(), &directory, 1, true);
    fs::remove_file(removed).unwrap();
    copilot_transcript(home.path(), &directory, 2, true);
    copilot_transcript(home.path(), home.path(), 3, true);
    let db = Connection::open(root.join("session-store.db")).unwrap();
    db.execute("UPDATE sessions SET summary = x'80' WHERE id = ?1", [id(1)])
        .unwrap();
    db.execute(
        "UPDATE sessions SET summary = ?1 WHERE id = ?2",
        ["字".repeat(1024), id(2)],
    )
    .unwrap();
    let list =
        || catalog::discover(&root, Provider::Copilot, &directory, None, Some(1), None).unwrap();
    let first = list();
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.items[0].native_conversation_id, id(2));
    assert_eq!(first.items[0].title, Some("字".repeat(341)));
    assert!(!first.has_more);
    db.execute_batch(
        "ALTER TABLE sessions RENAME TO original;
         CREATE TABLE sessions(id TEXT PRIMARY KEY, cwd TEXT, summary TEXT, created_at TEXT, updated_at TEXT) WITHOUT ROWID;
         INSERT INTO sessions SELECT * FROM original;",
    )
    .unwrap();
    assert_eq!(list(), first);
    let all = history::discover(&root, Provider::Copilot, None, Some(1), None).unwrap();
    assert_eq!(all.items, first.items);
    assert!(all.has_more);
}

#[test]
fn copilot_history_and_folder_page_over_readable_sessions_in_the_same_order() {
    let home = tempfile::tempdir().unwrap();
    let directory = workspace(home.path());
    let root = home.path().join(".copilot");
    for index in [1, 2, 3, 4] {
        let path = copilot_transcript(home.path(), &directory, index, true);
        if index == 2 {
            fs::remove_file(path).unwrap();
        }
    }
    let db = Connection::open(root.join("session-store.db")).unwrap();
    db.execute(
        "UPDATE sessions SET updated_at = NULL, created_at = '2026-10-01' WHERE id = ?1",
        [id(4)],
    )
    .unwrap();
    let list = |cursor: Option<&str>| {
        catalog::discover(&root, Provider::Copilot, &directory, cursor, Some(2), None)
    };
    let first = list(None).unwrap();
    assert_eq!(first.items[0].native_conversation_id, id(4));
    assert_eq!(first.items[1].native_conversation_id, id(1));
    assert_eq!(
        first,
        history::discover(&root, Provider::Copilot, None, Some(2), None).unwrap()
    );
    let bytes = serde_json::to_vec(&first.items[0]).unwrap().len();
    let small = history::discover(&root, Provider::Copilot, None, Some(2), Some(bytes)).unwrap();
    assert_eq!(small.items, first.items[..1]);
    let rest = list(small.next_cursor.as_deref()).unwrap();
    assert_eq!(rest.items[0].native_conversation_id, id(1));
    assert_eq!(rest.items[1].native_conversation_id, id(3));
    assert!(!rest.has_more);
    assert!(history::discover(&root, Provider::Copilot, None, Some(1), Some(bytes - 1)).is_err());
    let cursor = first.next_cursor.as_deref().unwrap();
    let last = list(Some(cursor)).unwrap();
    assert_eq!(last.items.len(), 1);
    assert_eq!(last.items[0].native_conversation_id, id(3));
    assert!(!last.has_more);
    assert_eq!(
        last,
        history::discover(&root, Provider::Copilot, Some(cursor), Some(2), None).unwrap()
    );
    db.execute(
        "UPDATE sessions SET cwd = 'elsewhere' WHERE id = ?1",
        [id(1)],
    )
    .unwrap();
    assert!(list(Some(cursor)).is_err());
}
