use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

use document::{
    Answer, Assets, CONTRACT, Catchup, ClosedReason, Format, Frame, Guide, Ordered, Refused,
    Snapshot, ToClient, ToDocument, Unreadable, Unwritable, Viewer, contract,
};
use documents::{Documents, Formats, Pipe, format};
use serde_json::{Value, json};

struct Notes;

type Model = BTreeMap<String, String>;
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

impl Format for Notes {
    type Model = Model;
    type Change = (String, String);
    type Query = Value;

    fn read(file: &[u8], _assets: &mut Assets) -> Result<Model, Unreadable> {
        serde_json::from_slice(file).map_err(|error| Unreadable(error.to_string()))
    }

    fn snapshot(model: &Model) -> Snapshot {
        Snapshot(json!(model))
    }

    fn apply(
        model: &mut Model,
        change: (String, String),
        _since: &[Ordered<(String, String)>],
        _assets: &mut Assets,
    ) -> Result<(String, String), Refused> {
        model.insert(change.0.clone(), change.1.clone());
        Ok(change)
    }

    fn compare(from: &Model, to: &Model) -> Vec<(String, String)> {
        to.iter()
            .filter(|(key, value)| from.get(*key) != Some(value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    fn write(model: &Model, _file: &[u8], _assets: &Assets) -> Result<Vec<u8>, Unwritable> {
        serde_json::to_vec(model).map_err(|error| Unwritable(error.to_string()))
    }

    fn query(_model: &Model, query: Value) -> Answer {
        Answer(query)
    }

    fn seals(change: &Self::Change) -> bool {
        change.0 == "redacted"
    }

    fn guide() -> Guide {
        Guide {
            format: "notes".to_owned(),
            ops: Vec::new(),
        }
    }
}

struct Rig {
    _folder: tempfile::TempDir,
    state: PathBuf,
    file: PathBuf,
    documents: Documents,
}

fn formats() -> Formats {
    Formats::default().with("notes", format::<Notes>())
}

fn rig() -> TestResult<Rig> {
    let folder = tempfile::tempdir()?;
    let state = folder.path().join("state");
    let file = folder.path().join("a.notes");
    std::fs::write(&file, "{}")?;
    let documents = Documents::new(&state, formats());
    Ok(Rig {
        _folder: folder,
        state,
        file,
        documents,
    })
}

fn viewer(name: &str) -> Viewer {
    Viewer {
        id: name.to_owned(),
        name: name.to_owned(),
        can_edit: true,
    }
}

async fn message(pipe: &mut Pipe) -> TestResult<ToClient> {
    let frame = tokio::time::timeout(Duration::from_secs(10), pipe.receive())
        .await?
        .ok_or("the document closed before the next message")?;
    match contract::decode(&frame)? {
        Frame::Message(message) => Ok(message),
        Frame::Asset { .. } => Err("expected a document message, got an asset".into()),
    }
}

async fn connect(documents: &Documents, path: &Path, name: &str) -> TestResult<(Pipe, ToClient)> {
    let mut pipe = documents.open(path, viewer(name)).await?;
    let join = ToDocument::Join {
        contract: CONTRACT,
        client: name.to_owned(),
        epoch: 0,
        rev: 0,
        fresh: true,
    };
    pipe.send(contract::encode_message(&join)).await?;
    let answer = message(&mut pipe).await?;
    Ok((pipe, answer))
}

async fn joined(documents: &Documents, path: &Path, name: &str) -> TestResult<Pipe> {
    let (pipe, answer) = connect(documents, path, name).await?;
    assert!(matches!(answer, ToClient::Joined { .. }));
    Ok(pipe)
}

async fn change(pipe: &Pipe, seq: u64, base: u64, key: &str, value: &str) -> TestResult {
    let change = ToDocument::Change {
        seq,
        base,
        body: json!([key, value]),
    };
    pipe.send(contract::encode_message(&change)).await?;
    Ok(())
}

fn noise(seed: u64) -> TestResult<String> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut bytes = vec![0u8; 1024 * 1024];
    for chunk in bytes.chunks_exact_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        for (slot, byte) in chunk.iter_mut().zip(state.to_le_bytes()) {
            *slot = b'0' + (byte & 0x1f);
        }
    }
    Ok(String::from_utf8(bytes)?)
}

fn file_value(path: &Path, key: &str) -> TestResult<Option<String>> {
    let file: Model = serde_json::from_slice(&std::fs::read(path)?)?;
    Ok(file.get(key).cloned())
}

#[tokio::test]
async fn a_delayed_seal_replaces_the_original_only_after_a_successful_save() -> TestResult {
    let rig = rig()?;
    std::fs::write(&rig.file, r#"{"redacted":"private"}"#)?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    std::fs::write(&rig.file, b"unfinished")?;
    change(&ana, 1, 0, "redacted", "removed").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    assert!(matches!(
        message(&mut ana).await?,
        ToClient::Saved { waits: true, .. }
    ));
    let original = std::fs::read_dir(&rig.state)?
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("original"))
        .find(|file| file.exists())
        .ok_or("no journal")?;
    assert_eq!(
        file_value(&original, "redacted")?.as_deref(),
        Some("private")
    );
    std::fs::write(&rig.file, r#"{"redacted":"private"}"#)?;
    assert!(matches!(
        message(&mut ana).await?,
        ToClient::Saved { waits: false, .. }
    ));
    change(&ana, 2, 1, "a2", "after").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    assert_eq!(
        file_value(&original, "redacted")?.as_deref(),
        Some("removed")
    );
    assert_eq!(
        file_value(&rig.file, "redacted")?.as_deref(),
        Some("removed")
    );
    rig.documents.close().await;
    Ok(())
}

#[tokio::test]
async fn a_clean_close_saves_and_leaves_no_journal() -> TestResult {
    let rig = rig()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    change(&ana, 1, 0, "a1", "x").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    rig.documents.close().await;
    assert_eq!(file_value(&rig.file, "a1")?.as_deref(), Some("x"));
    let left: Vec<String> = std::fs::read_dir(&rig.state)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<std::io::Result<_>>()?;
    assert_eq!(left, ["taken.json"]);
    Ok(())
}

#[tokio::test]
async fn after_a_clean_close_a_client_learns_that_the_document_took_its_batch() -> TestResult {
    let rig = rig()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    change(&ana, 1, 0, "a1", "x").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    rig.documents.close().await;
    let documents = Documents::new(&rig.state, formats());
    let mut again = documents.open(&rig.file, viewer("ana")).await?;
    let join = ToDocument::Join {
        contract: CONTRACT,
        client: "ana".to_owned(),
        epoch: 0,
        rev: 0,
        fresh: false,
    };
    again.send(contract::encode_message(&join)).await?;
    assert!(matches!(
        message(&mut again).await?,
        ToClient::Joined { seq: Some(1), .. }
    ));
    documents.close().await;
    Ok(())
}

fn a1_comes_back(state: &Path, file: &Path) -> TestResult {
    assert_eq!(file_value(file, "a1")?, None);
    let restarted = tokio::runtime::Runtime::new()?;
    restarted.block_on(async {
        let documents = Documents::new(state, formats());
        let (mut ben, answer) = connect(&documents, file, "ben").await?;
        assert!(matches!(answer, ToClient::Joined { rev: 1, .. }));
        assert!(matches!(
            message(&mut ben).await?,
            ToClient::Saved { rev: 1, .. }
        ));
        assert_eq!(file_value(file, "a1")?.as_deref(), Some("kept"));
        documents.close().await;
        Ok(())
    })
}

fn interrupted_edit() -> TestResult<(tempfile::TempDir, PathBuf, PathBuf)> {
    let folder = tempfile::tempdir()?;
    let state = folder.path().join("state");
    let file = folder.path().join("a.notes");
    std::fs::write(&file, "{}")?;
    let crashed = tokio::runtime::Runtime::new()?;
    crashed.block_on(async {
        let documents = Documents::new(&state, formats());
        let mut ana = joined(&documents, &file, "ana").await?;
        change(&ana, 1, 0, "a1", "kept").await?;
        assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
        std::mem::forget(ana);
        std::mem::forget(documents);
        TestResult::Ok(())
    })?;
    crashed.shutdown_background();
    Ok((folder, state, file))
}

#[test]
fn a_restart_keeps_each_change_that_got_an_answer() -> TestResult {
    let (_folder, state, file) = interrupted_edit()?;
    a1_comes_back(&state, &file)?;
    Ok(())
}

#[test]
fn an_unreplayable_edit_leaves_the_saved_file_readable_and_the_history_untouched() -> TestResult {
    let (_folder, state, file) = interrupted_edit()?;
    let records = std::fs::read_dir(&state)?
        .flatten()
        .map(|entry| entry.path().join("records"))
        .find(|path| path.is_file())
        .ok_or("missing journal records")?;
    let original = std::fs::read(&records)?;
    let mut gap = original.clone();
    let rev = br#""rev":1"#;
    let at = gap
        .windows(rev.len())
        .position(|part| part == rev)
        .ok_or("missing first revision")?;
    gap[at + rev.len() - 1] = b'2';
    gap.extend_from_slice(&[0, 0]);
    std::fs::write(&records, &gap)?;
    let restarted = tokio::runtime::Runtime::new()?;
    restarted.block_on(async {
        for name in ["ana", "ben"] {
            let documents = Documents::new(&state, formats());
            let (mut pipe, answer) = connect(&documents, &file, name).await?;
            assert!(matches!(
                answer,
                ToClient::Joined {
                    can_edit: false,
                    recovery: true,
                    rev: 0,
                    ..
                }
            ));
            change(&pipe, 1, 0, "a1", "replacement").await?;
            assert!(matches!(
                message(&mut pipe).await?,
                ToClient::Refused { .. }
            ));
            documents.close().await;
            assert_eq!(std::fs::read(&records)?, gap);
            assert_eq!(file_value(&file, "a1")?, None);
        }
        TestResult::Ok(())
    })?;
    std::fs::write(&records, original)?;
    a1_comes_back(&state, &file)?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn closing_after_an_old_file_returns_keeps_the_acknowledged_save() -> TestResult {
    let rig = rig()?;
    let original = br#"{"a1":"original"}"#;
    std::fs::write(&rig.file, original)?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    change(&ana, 1, 0, "a1", "kept").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    assert!(matches!(
        message(&mut ana).await?,
        ToClient::Saved {
            rev: 1,
            waits: false
        }
    ));
    std::fs::write(&rig.file, original)?;
    rig.documents.close().await;
    assert_eq!(file_value(&rig.file, "a1")?.as_deref(), Some("kept"));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn close_merges_an_external_replacement_before_the_next_file_check() -> TestResult {
    let rig = rig()?;
    std::fs::write(&rig.file, r#"{"b1":"old"}"#)?;
    let neighbor = rig.file.with_file_name(".a.notes.saving");
    std::fs::write(&neighbor, b"unrelated")?;
    let modified = std::fs::metadata(&rig.file)?.modified()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    change(&ana, 1, 0, "a1", "from ana").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    let other = rig.file.with_file_name("replacement");
    std::fs::write(&other, r#"{"b1":"new"}"#)?;
    std::fs::File::options()
        .write(true)
        .open(&other)?
        .set_modified(modified)?;
    std::fs::rename(&other, &rig.file)?;
    rig.documents.close().await;
    assert_eq!(file_value(&rig.file, "a1")?.as_deref(), Some("from ana"));
    assert_eq!(file_value(&rig.file, "b1")?.as_deref(), Some("new"));
    assert_eq!(std::fs::read(&neighbor)?, b"unrelated");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn close_preserves_an_unreadable_external_write_and_the_local_journal() -> TestResult {
    let rig = rig()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    change(&ana, 1, 0, "a1", "from ana").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    std::fs::write(&rig.file, b"unfinished")?;
    rig.documents.close().await;
    assert_eq!(std::fs::read(&rig.file)?, b"unfinished");
    std::fs::write(&rig.file, r#"{"b1":"finished"}"#)?;
    let reopened = Documents::new(&rig.state, formats());
    let (_ben, answer) = connect(&reopened, &rig.file, "ben").await?;
    assert!(matches!(answer, ToClient::Joined {
        catchup: Catchup::Snapshot { snapshot }, ..
    } if snapshot == json!({"a1":"from ana", "b1":"finished"})));
    reopened.close().await;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_repaired_file_with_the_same_length_and_timestamp_recovers_the_pending_edit() -> TestResult
{
    use std::io::Write as _;

    let rig = rig()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    change(&ana, 1, 0, "a1", "from ana").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    let repaired = br#"{"b1":"from disk"}"#;
    std::fs::write(&rig.file, vec![b'?'; repaired.len()])?;
    assert!(matches!(
        message(&mut ana).await?,
        ToClient::Saved { waits: true, .. }
    ));
    let mut file = std::fs::OpenOptions::new().write(true).open(&rig.file)?;
    let modified = file.metadata()?.modified()?;
    file.write_all(repaired)?;
    file.set_modified(modified)?;
    drop(file);
    rig.documents.close().await;
    assert_eq!(file_value(&rig.file, "a1")?.as_deref(), Some("from ana"));
    assert_eq!(file_value(&rig.file, "b1")?.as_deref(), Some("from disk"));
    Ok(())
}

#[tokio::test]
async fn a_write_of_another_program_merges_in() -> TestResult {
    let rig = rig()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    change(&ana, 1, 0, "a1", "from ana").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    std::fs::write(&rig.file, r#"{"b1":"from script"}"#)?;
    match message(&mut ana).await? {
        ToClient::Changed(changed) => assert_eq!(changed.author, "Another program"),
        other => panic!("{other:?}"),
    }
    rig.documents.close().await;
    assert_eq!(file_value(&rig.file, "a1")?.as_deref(), Some("from ana"));
    assert_eq!(file_value(&rig.file, "b1")?.as_deref(), Some("from script"));
    Ok(())
}

#[tokio::test]
async fn a_file_made_again_after_its_removal_opens_with_the_edits_that_waited() -> TestResult {
    let rig = rig()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    change(&ana, 1, 0, "a1", "from ana").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    std::fs::remove_file(&rig.file)?;
    assert!(matches!(
        message(&mut ana).await?,
        ToClient::Closed {
            reason: ClosedReason::Removed
        }
    ));
    std::fs::write(&rig.file, r#"{"b1":"from script"}"#)?;
    let (ben, cat) = tokio::try_join!(
        connect(&rig.documents, &rig.file, "ben"),
        connect(&rig.documents, &rig.file, "cat"),
    )?;
    for (_, answer) in [ben, cat] {
        match answer {
            ToClient::Joined {
                catchup: Catchup::Snapshot { snapshot },
                ..
            } => assert_eq!(snapshot, json!({ "a1": "from ana", "b1": "from script" })),
            other => panic!("{other:?}"),
        }
    }
    rig.documents.close().await;
    assert_eq!(file_value(&rig.file, "a1")?.as_deref(), Some("from ana"));
    assert_eq!(file_value(&rig.file, "b1")?.as_deref(), Some("from script"));
    Ok(())
}

#[tokio::test]
async fn an_unedited_document_needs_no_log_and_a_failed_first_write_is_never_confirmed()
-> TestResult {
    let rig = rig()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    assert!(!rig.state.exists());
    std::fs::write(&rig.state, b"occupied")?;
    change(&ana, 1, 0, "a1", "pending").await?;
    assert!(matches!(
        message(&mut ana).await?,
        ToClient::Closed {
            reason: ClosedReason::Failed
        }
    ));
    assert_eq!(std::fs::read(&rig.file)?, b"{}");
    Ok(())
}

#[tokio::test]
async fn removing_an_unedited_file_from_disk_leaves_no_journal() -> TestResult {
    let rig = rig()?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    std::fs::remove_file(&rig.file)?;
    assert!(matches!(
        message(&mut ana).await?,
        ToClient::Closed {
            reason: ClosedReason::Removed
        }
    ));
    while ana.receive().await.is_some() {}
    let dirs: Vec<_> = std::fs::read_dir(&rig.state)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .collect();
    assert!(dirs.is_empty(), "leftover journals: {dirs:?}");
    Ok(())
}

#[tokio::test]
async fn shutdown_waits_for_an_open_still_resolving_its_path() -> TestResult {
    let rig = rig()?;
    let (opened, ()) = tokio::join!(
        biased;
        rig.documents.open(&rig.file, viewer("ana")),
        rig.documents.close(),
    );
    assert!(opened?.is_closed());
    Ok(())
}

#[tokio::test]
async fn cancelling_an_open_does_not_let_shutdown_miss_its_journal() -> TestResult {
    struct Paused {
        entered: tokio::sync::mpsc::UnboundedSender<std::sync::mpsc::Sender<()>>,
        executor: std::thread::ThreadId,
    }

    impl documents::Opener for Paused {
        fn opens(&self, _: &[u8]) -> bool {
            true
        }

        fn open(
            &self,
            file: Vec<u8>,
            epoch: u64,
            taken: std::collections::HashMap<String, document::Seq>,
        ) -> Result<Box<dyn documents::Live>, Unreadable> {
            let (resume, wait) = std::sync::mpsc::channel();
            self.entered
                .send(resume)
                .map_err(|_| Unreadable("test stopped".into()))?;
            assert_ne!(self.executor, std::thread::current().id());
            wait.recv().map_err(|_| Unreadable("test stopped".into()))?;
            format::<Notes>().open(file, epoch, taken)
        }

        fn restore(
            &self,
            _: Vec<u8>,
            _: document::Restored,
            _: &[Vec<u8>],
        ) -> Result<Box<dyn documents::Live>, Unreadable> {
            Err(Unreadable("unexpected restore".into()))
        }
    }

    let rig = rig()?;
    let (entered, mut waiting) = tokio::sync::mpsc::unbounded_channel();
    let paused = Paused {
        entered,
        executor: std::thread::current().id(),
    };
    let documents = Documents::new(
        &rig.state,
        Formats::default()
            .with("notes", Box::new(paused))
            .with("other", format::<Notes>()),
    );
    let opener = documents.clone();
    let file = rig.file.clone();
    let mut opening = tokio::spawn(async move { opener.open(&file, viewer("ana")).await });
    let resume = tokio::select! {
        _ = &mut opening => return Err("the opener did not pause".into()),
        paused = waiting.recv() => paused.ok_or("missing open")?,
    };
    let other = rig.state.with_extension("other");
    std::fs::write(&other, b"{}")?;
    let mut removing = Box::pin(documents.close_for_removal(&rig.file));
    let mut unrelated = std::pin::pin!(documents.open(&other, viewer("bea")));
    let second = tokio::select! {
        biased;
        () = &mut removing => return Err("removal skipped a pending writer".into()),
        opened = tokio::time::timeout(Duration::from_secs(10), &mut unrelated) => opened??,
    };
    drop(second);
    drop(removing);
    opening.abort();
    assert!(opening.await.is_err_and(|error| error.is_cancelled()));

    let mut close = std::pin::pin!(documents.close());
    tokio::select! {
        biased;
        () = &mut close => return Err("shutdown skipped the opening file".into()),
        () = std::future::ready(()) => {}
    }
    resume.send(())?;
    close.await;
    assert!(!rig.state.exists());
    Ok(())
}

#[tokio::test]
async fn two_spellings_of_a_path_open_one_document() -> TestResult {
    let rig = rig()?;
    let folder = rig.file.parent().ok_or("missing test folder")?;
    std::fs::create_dir(folder.join("sub"))?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    let mut ben = joined(&rig.documents, &folder.join("sub/../a.notes"), "ben").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Peer(_)));
    change(&ana, 1, 0, "a1", "from ana").await?;
    assert!(matches!(message(&mut ben).await?, ToClient::Changed(_)));
    Ok(())
}

#[tokio::test]
async fn a_view_that_reads_nothing_loses_its_pipe_and_others_go_on() -> TestResult {
    let rig = rig()?;
    let slow = joined(&rig.documents, &rig.file, "slow").await?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    let mut unread = slow;
    let mut left = false;
    for seq in 1..=20 {
        change(&ana, seq, seq - 1, "a1", &noise(seq)?).await?;
        loop {
            match message(&mut ana).await? {
                ToClient::Changed(_) => break,
                ToClient::Left { .. } => left = true,
                _ => {}
            }
        }
        if left {
            break;
        }
    }
    assert!(left);
    let mut frames = 0;
    while unread.receive().await.is_some() {
        frames += 1;
    }
    assert!(frames < 20, "{frames} frames waited");
    Ok(())
}

#[tokio::test]
async fn closing_without_reading_replies_keeps_edits_across_command_batches() -> TestResult {
    let rig = rig()?;
    let ana = joined(&rig.documents, &rig.file, "ana").await?;
    for seq in 1..=100 {
        change(&ana, seq, seq - 1, "last", &seq.to_string()).await?;
    }
    drop(ana);
    rig.documents.close().await;
    assert_eq!(file_value(&rig.file, "last")?.as_deref(), Some("100"));
    Ok(())
}

#[tokio::test]
async fn a_reopened_sealed_journal_never_rebases_onto_unredacted_original_when_refresh_fails()
-> TestResult {
    use std::io::Write as _;

    let rig = rig()?;
    std::fs::write(&rig.file, r#"{"redacted":"private"}"#)?;
    let mut ana = joined(&rig.documents, &rig.file, "ana").await?;
    std::fs::write(&rig.file, b"unfinished")?;
    change(&ana, 1, 0, "redacted", "removed").await?;
    assert!(matches!(message(&mut ana).await?, ToClient::Changed(_)));
    assert!(matches!(
        message(&mut ana).await?,
        ToClient::Saved { waits: true, .. }
    ));
    drop(ana);
    rig.documents.close().await;

    // Simulate a prior save of rev 1 whose post-save journal rotation failed,
    // followed by an unreadable external file on disk.
    let journal_dir = std::fs::read_dir(&rig.state)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.join("records").exists())
        .ok_or("no journal")?;
    let mut records = std::fs::OpenOptions::new()
        .append(true)
        .open(journal_dir.join("records"))?;
    let mut saved_record = Vec::with_capacity(1 + 4 + 8 + 32);
    saved_record.push(1u8); // SAVED
    saved_record.extend_from_slice(&40u32.to_be_bytes());
    saved_record.extend_from_slice(&1u64.to_be_bytes());
    saved_record.extend_from_slice(&[7u8; 32]);
    records.write_all(&saved_record)?;
    records.sync_data()?;
    drop(records);

    // Reopen without sweep (same Documents manager) while disk is unreadable (refresh() returns Ok(None)).
    let (_, joined_msg) = connect(&rig.documents, &rig.file, "ben").await?;
    let ToClient::Joined {
        rev,
        catchup: Catchup::Snapshot { snapshot },
        ..
    } = joined_msg
    else {
        return Err("expected snapshot".into());
    };
    assert_eq!(rev, 1);
    assert_eq!(snapshot["redacted"], "removed");

    // The journal must NOT have rotated onto the stale rev-0 original bytes.
    let meta: Value = serde_json::from_slice(&std::fs::read(journal_dir.join("meta.json"))?)?;
    assert_eq!(meta["firstRev"], 0);
    assert_eq!(
        file_value(&journal_dir.join("original"), "redacted")?.as_deref(),
        Some("private")
    );
    Ok(())
}
