//! Isolated workers for an open checkout. The root is fixed by the session host.
//! Only a typed request crosses this boundary. In particular neither programs nor
//! command lines can be supplied by the page.

use std::{
    io::{self, Read as _, Write as _},
    path::PathBuf,
    time::Duration,
};

use same_file::Handle;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{
    Access, DURING_COMMIT, MAX_FRAME,
    language::{Jump, Languages},
};
use crate::Error;

mod files;
mod repository;
mod reveal;
mod writing;

pub(super) use files::check_path;
pub(crate) use reveal::prepare_reveal;

#[cfg(test)]
mod tests;

pub(super) type Reply<T = Value> = Result<T, &'static str>;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Failure {
    code: &'static str,
    detail: String,
}

impl From<&'static str> for Failure {
    fn from(code: &'static str) -> Self {
        Self {
            code,
            detail: String::new(),
        }
    }
}

impl Failure {
    pub(super) fn tool(code: &'static str, name: &'static str) -> Self {
        Self {
            code,
            detail: name.into(),
        }
    }
}

pub(super) type Answer<T = Value> = Result<T, Failure>;

pub(super) struct Folder {
    pub(super) root: PathBuf,
    directory: Handle,
    host_gone: CancellationToken,
}

/// The host can classify requests without decoding file contents. The
/// worker borrows only the arguments of that operation from the JSON frame.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Operation {
    Watch,
    CancelJump,
    Jump,
    Status,
    List,
    Search,
    Read,
    Save,
    Diff,
    History,
    Commit,
    Stage,
    Unstage,
    CommitStaged,
}

struct Arguments<'a>(&'a Value);

impl<'a> Arguments<'a> {
    fn get<T: Deserialize<'a>>(&self, key: &str) -> Reply<T> {
        T::deserialize(&self.0[key]).map_err(|_| "invalid")
    }
}

impl Folder {
    pub(super) fn new(root: PathBuf) -> crate::Result<Self> {
        let root = kodosi_os::fs::canonicalize(&root)?;
        let directory = Handle::from_file(kodosi_os::fs::open_dir(&root)?)?;
        Ok(Self {
            root,
            directory,
            host_gone: CancellationToken::new(),
        })
    }

    pub(super) fn check(&self) -> Reply<()> {
        if std::fs::symlink_metadata(&self.root).is_ok_and(|m| m.is_dir())
            && Handle::from_path(&self.root).is_ok_and(|dir| dir == self.directory)
        {
            Ok(())
        } else {
            Err("changed")
        }
    }

    async fn request(&self, op: Operation, input: &Value) -> Answer {
        self.check()?;
        let args = Arguments(input);
        match op {
            Operation::Status => self.status().await,
            Operation::List => self.list(args.get::<Option<_>>("path")?.unwrap_or_default()),
            Operation::Search => self.search(args.get("query")?).await,
            Operation::Read => self.read(args.get("path")?, args.get("knownVersion")?),
            Operation::Save => {
                self.save(args.get("path")?, args.get("version")?, args.get("text")?)
            }
            Operation::Diff => {
                self.diff(
                    args.get("path")?,
                    args.get::<Option<_>>("staged")?.unwrap_or_default(),
                    args.get("commit")?,
                    args.get("knownVersion")?,
                )
                .await
            }
            Operation::History => self.history(args.get("skip")?, args.get("head")?).await,
            Operation::Commit => self.commit(args.get("commit")?).await,
            Operation::Stage | Operation::Unstage => {
                let version = (op == Operation::Stage)
                    .then(|| args.get("version"))
                    .transpose()?;
                return self
                    .stage(args.get("path")?, args.get("index")?, version)
                    .await;
            }
            Operation::CommitStaged => {
                return self
                    .commit_staged(args.get("index")?, args.get("message")?)
                    .await;
            }
            Operation::Jump | Operation::Watch | Operation::CancelJump => {
                return Err("invalid".into());
            }
        }
        .map_err(Failure::from)
    }
}

fn receive() -> crate::Result<Option<(Vec<u8>, bool)>> {
    let mut input = io::stdin().lock();
    let mut count = [0; 4];
    if input.read(&mut count[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut count[1..])?;
    let header = u32::from_le_bytes(count);
    let len = (header & !DURING_COMMIT) as usize;
    if len > MAX_FRAME {
        return Err(Error::Invalid("Invalid Code frame length.".into()));
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(Some((bytes, header & DURING_COMMIT != 0)))
}

fn answer(id: u64, result: Answer) -> crate::Result<()> {
    let mut packet = json!({"id":id});
    match result {
        Ok(value) => packet["result"] = value,
        Err(Failure { code, detail }) => {
            packet["error"] = json!(code);
            if !detail.is_empty() {
                packet["detail"] = Value::String(detail);
            }
        }
    }
    send(&packet)
}

fn send(packet: &Value) -> crate::Result<()> {
    let mut bytes = serde_json::to_vec(packet)?;
    if bytes.len() > MAX_FRAME {
        bytes = serde_json::to_vec(&json!({"id": packet["id"], "error": "tooLarge"}))?;
    }
    let mut output = io::stdout().lock();
    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
    output.write_all(&bytes)?;
    output.flush()?;
    Ok(())
}

pub(super) async fn serve(root: PathBuf) -> crate::Result<()> {
    let folder = Folder::new(root)?;
    // The host keeps this pipe open through an in-flight write, even if the
    // last viewer leaves. Reading ahead detects an actual host exit mid-hook.
    let gone = folder.host_gone.clone();
    let (sender, mut inbox) = tokio::sync::mpsc::channel(1);
    let reader = tokio::task::spawn_blocking(move || -> crate::Result<()> {
        let _on_exit = gone.drop_guard();
        let (stop, _) = tokio::sync::watch::channel(());
        while let Some((bytes, committing)) = receive()? {
            if bytes.is_empty() {
                stop.send_replace(());
            } else if sender
                .blocking_send((bytes, committing, stop.subscribe()))
                .is_err()
            {
                break;
            }
        }
        Ok(())
    });
    let mut languages = Languages::default();
    while let Some((bytes, committing, stop)) = languages.while_idle(inbox.recv()).await {
        let request: Value = serde_json::from_slice(&bytes)?;
        let Some(id) = request["id"].as_u64() else {
            answer(0, Err("invalid".into()))?;
            continue;
        };
        let Ok(op) = Operation::deserialize(&request["op"]) else {
            answer(id, Err("invalid".into()))?;
            continue;
        };
        let mut result = if op.access() == Access::GitWrite {
            folder.request(op, &request).await
        } else {
            let reply = async {
                if op == Operation::Jump {
                    folder.check()?;
                    let jump = Jump::deserialize(&request).map_err(|_| "invalid")?;
                    let preview = |locations| {
                        drop(send(
                            &json!({"event":"matches","id":id,"locations":locations}),
                        ));
                    };
                    let result = languages.request(&folder, jump, stop, preview).await?;
                    Ok(json!(result))
                } else {
                    folder.request(op, &request).await
                }
            };
            // Allow time to close the document before abandoning a stuck pipe.
            let seconds = if op == Operation::Jump { 105 } else { 30 };
            tokio::select! {
                () = folder.host_gone.cancelled() => break,
                result = tokio::time::timeout(Duration::from_secs(seconds), reply) =>
                    result.unwrap_or_else(|_| Err("busy".into())),
            }
        };
        if folder.host_gone.is_cancelled() {
            break;
        }
        // Hooks can temporarily put away unstaged changes. These reads
        // are for viewing only and cannot authorize a future write.
        if committing && let Ok(value) = &mut result {
            match op {
                Operation::Status => value["index"] = json!(""),
                Operation::Read if value["unchanged"] != true => value["editable"] = json!(false),
                _ => (),
            }
            value["committing"] = json!(true);
        }
        answer(id, result)?;
    }
    reader.await.map_err(io::Error::other)?
}
