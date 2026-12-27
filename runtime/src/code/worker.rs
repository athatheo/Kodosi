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
    DURING_COMMIT, MAX_FRAME, Operation,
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

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request<'a> {
    Status,
    List {
        path: Option<&'a str>,
    },
    Search {
        query: &'a str,
    },
    Read {
        path: &'a str,
        #[serde(rename = "knownVersion")]
        known_version: Option<&'a str>,
    },
    Save {
        path: &'a str,
        version: &'a str,
        text: &'a str,
    },
    Diff {
        path: &'a str,
        #[serde(default)]
        staged: bool,
        commit: Option<&'a str>,
        #[serde(rename = "knownVersion")]
        known_version: Option<&'a str>,
    },
    History {
        #[serde(default)]
        skip: usize,
        head: Option<&'a str>,
    },
    Commit {
        commit: &'a str,
    },
    Stage {
        path: &'a str,
        index: &'a str,
        version: &'a str,
    },
    Unstage {
        path: &'a str,
        index: &'a str,
    },
    CommitStaged {
        index: &'a str,
        message: &'a str,
    },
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

    async fn request(&self, input: &Value) -> Answer {
        self.check()?;
        let request = Request::deserialize(input).map_err(|_| "invalid")?;
        match request {
            Request::Status => self.status().await,
            Request::List { path } => self.list(path.unwrap_or_default()),
            Request::Search { query } => self.search(query).await,
            Request::Read {
                path,
                known_version,
            } => self.read(path, known_version),
            Request::Save {
                path,
                version,
                text,
            } => self.save(path, version, text),
            Request::Diff {
                path,
                staged,
                commit,
                known_version,
            } => self.diff(path, staged, commit, known_version).await,
            Request::History { skip, head } => self.history(skip, head).await,
            Request::Commit { commit } => self.commit(commit).await,
            Request::Stage {
                path,
                index,
                version,
            } => return self.stage(path, index, Some(version)).await,
            Request::Unstage { path, index } => return self.stage(path, index, None).await,
            Request::CommitStaged { index, message } => {
                return self.commit_staged(index, message).await;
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
        let op = Operation::of(request["op"].as_str().unwrap_or_default());
        let mut result = if op.git_write() {
            folder.request(&request).await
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
                    let locations = languages.request(&folder, jump, stop, preview).await?;
                    Ok(json!({"locations":locations}))
                } else {
                    folder.request(&request).await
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
            match request["op"].as_str() {
                Some("status") => value["index"] = json!(""),
                Some("read") if value["unchanged"] != true => value["editable"] = json!(false),
                _ => (),
            }
            value["committing"] = json!(true);
        }
        answer(id, result)?;
    }
    reader.await.map_err(io::Error::other)?
}
