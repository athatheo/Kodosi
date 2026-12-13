use std::path::{Path, PathBuf};

use documents::{Documents, Viewer};
use serde_json::{Value, json};

use crate::{Agents, ApplyArguments, Command, Failed, ReadArguments, formats};

struct Rig {
    folder: tempfile::TempDir,
    agents: Agents,
    agent: Viewer,
}

fn rig() -> Rig {
    let folder = tempfile::tempdir().unwrap();
    let documents = Documents::new(folder.path().join("state"), formats());
    Rig {
        agents: Agents::new(documents),
        folder,
        agent: Viewer {
            id: "agent".to_owned(),
            name: "Agent".to_owned(),
            can_edit: true,
        },
    }
}

impl Rig {
    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    async fn run(&self, command: Command) -> Result<Value, Failed> {
        let text = self.agents.run(&self.agent, command).await?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn read(&self, file: &Path) -> Value {
        self.run(Command::Read(ReadArguments {
            file: file.to_owned(),
            place: None,
        }))
        .await
        .unwrap()
    }

    async fn apply(&self, file: &Path, base: u64, ops: Value) -> Result<Value, Failed> {
        self.run(Command::Apply(ApplyArguments {
            file: file.to_owned(),
            ops: ops.to_string(),
            base,
            track: false,
        }))
        .await
    }
}

fn rev_of(read: &Value) -> u64 {
    read["rev"].as_u64().unwrap()
}

#[tokio::test]
async fn an_agent_waits_for_its_own_answer_and_not_for_a_change_of_the_same_number() {
    let rig = rig();
    let file = rig.path("notes.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let base = rev_of(&rig.read(&file).await);
    let other = Viewer {
        id: "other".to_owned(),
        name: "Other".to_owned(),
        can_edit: true,
    };
    rig.agents
        .run(
            &other,
            Command::Apply(ApplyArguments {
                file: file.clone(),
                ops: json!([{ "op": "insertLines", "text": "zero", "after": 0 }]).to_string(),
                base,
                track: false,
            }),
        )
        .await
        .unwrap();
    let late = rig
        .apply(&file, base, json!([{ "op": "deleteLines", "from": 2 }]))
        .await;
    assert!(
        matches!(&late, Err(Failed::Refused(detail)) if detail.contains("Other")),
        "{late:?}"
    );
}

#[tokio::test]
async fn a_scoped_read_shows_the_agent_on_the_right_line_after_unicode_text() {
    let rig = rig();
    let file = rig.path("unicode.txt");
    std::fs::write(&file, "🌍\nsecond 🎵\nthird").unwrap();
    rig.run(Command::Read(ReadArguments {
        file: file.clone(),
        place: Some("2".into()),
    }))
    .await
    .unwrap();
    let other = Viewer {
        id: "reader".into(),
        name: "Reader".into(),
        can_edit: false,
    };
    let ask = || Command::Selection(crate::FileArguments { file: file.clone() });
    let selection = rig.agents.run(&other, ask()).await.unwrap();
    let people: Value = serde_json::from_str(&selection).unwrap();
    assert_eq!(people["people"][0]["place"]["lines"], "2");
    assert_eq!(people["people"][0]["place"]["selected"], "second 🎵");
    rig.read(&file).await;
    let selection = rig.agents.run(&other, ask()).await.unwrap();
    let people: Value = serde_json::from_str(&selection).unwrap();
    assert!(people["people"][0]["place"].is_null());
}

#[tokio::test]
async fn concurrent_commands_share_one_client_for_a_document() {
    let rig = rig();
    let file = rig.path("notes.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let client = || async {
        let seat = rig.agents.seat(&rig.agent, &file).await.unwrap();
        seat.client.clone()
    };
    let (one, two) = tokio::join!(client(), client());
    assert_eq!(one, two);
    rig.agents.documents.close().await;
}

#[tokio::test]
async fn a_rejoining_viewer_uses_the_current_edit_permission() {
    let mut rig = rig();
    let file = rig.path("notes.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let initial = rig.read(&file).await;
    rig.agent.can_edit = false;
    let read = rig.read(&file).await;
    assert_eq!(read["readOnly"], true);
    assert!(
        rig.apply(
            &file,
            rev_of(&initial),
            json!([{ "op": "deleteLines", "from": 1 }])
        )
        .await
        .is_err()
    );
    rig.agents.documents.close().await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\ntwo\n");
}

#[tokio::test]
async fn a_second_writer_cannot_replace_the_first_document() {
    let rig = rig();
    let file = rig.path("result.docx");
    let source = rig.path("source.md");
    std::fs::write(&source, "First writer").unwrap();
    rig.run(Command::New(crate::NewArguments {
        file: file.clone(),
        from: Some(source),
    }))
    .await
    .unwrap();
    let first = std::fs::read(&file).unwrap();
    let conflict = crate::publish_new(&file, b"second").unwrap_err();
    assert_eq!(conflict.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&file).unwrap(), first);
    assert!(rig.read(&file).await.to_string().contains("First writer"));
    rig.agents.documents.close().await;
}

#[tokio::test]
async fn a_file_of_operations_and_an_inline_edit_produce_the_same_change() {
    let rig = rig();
    let file = rig.path("ops.json");
    let op = json!({ "op": "insertLines", "text": "Ω", "after": 1 });
    std::fs::write(&file, op.to_string()).unwrap();
    let from_file = crate::parse_ops(file.display().to_string()).await.unwrap();
    let inline = crate::parse_ops(json!([op]).to_string()).await.unwrap();
    assert_eq!(from_file, inline);
    assert_eq!(
        crate::ops_change("docx", from_file, true, "Agent"),
        json!({
            "kind": "ops", "ops": [op], "track": true, "author": "Agent"
        })
    );
    assert_eq!(
        crate::ops_change("txt", inline, false, ""),
        json!({
            "kind": "ops", "ops": [op]
        })
    );
}
