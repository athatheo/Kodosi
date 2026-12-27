//! One isolated process per open checkout. The root is fixed by the session host.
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

use super::{
    MAX_FRAME,
    language::{Jump, Languages},
};
use crate::Error;

mod files;
mod repository;
mod writing;

#[cfg(test)]
mod tests;

pub(super) type Reply<T = Value> = Result<T, &'static str>;

#[derive(Debug, PartialEq, Eq)]
struct Failure {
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

type Answer = Result<Value, Failure>;

pub(super) struct Folder {
    pub(super) root: PathBuf,
    directory: Handle,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request<'a> {
    Status {
        base: Option<&'a str>,
    },
    List {
        path: Option<&'a str>,
    },
    Search {
        query: &'a str,
    },
    Version {
        path: &'a str,
        #[serde(default)]
        staged: bool,
    },
    Read {
        path: &'a str,
        commit: Option<&'a str>,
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
        base: Option<&'a str>,
    },
    History {
        #[serde(default)]
        skip: usize,
        head: Option<&'a str>,
        path: Option<&'a str>,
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
    Tools,
    InstallTypescript,
    Jump(#[serde(borrow)] Jump<'a>),
}

impl Folder {
    pub(super) fn new(root: PathBuf) -> crate::Result<Self> {
        let root = kodosi_os::fs::canonicalize(&root)?;
        let directory = Handle::from_file(kodosi_os::fs::open_dir(&root)?)?;
        Ok(Self { root, directory })
    }

    fn check(&self) -> Reply<()> {
        if std::fs::symlink_metadata(&self.root).is_ok_and(|m| m.is_dir())
            && Handle::from_path(&self.root).is_ok_and(|dir| dir == self.directory)
        {
            Ok(())
        } else {
            Err("changed")
        }
    }

    async fn request(&self, languages: &mut Languages, input: &Value) -> Answer {
        self.check()?;
        let request = Request::deserialize(input).map_err(|_| "invalid")?;
        match request {
            Request::Status { base } => self.status(base).await,
            Request::List { path } => self.list(path.unwrap_or_default()),
            Request::Search { query } => self.search(query).await,
            Request::Version { path, staged } => {
                let version = self.file_token(path, staged).await?;
                Ok(json!({"version": version}))
            }
            Request::Read { path, commit } => self.read(path, commit).await,
            Request::Save {
                path,
                version,
                text,
            } => self.save(path, version, text),
            Request::Diff {
                path,
                staged,
                commit,
                base,
            } => self.diff(path, staged, commit, base).await,
            Request::History { skip, head, path } => self.history(skip, head, path).await,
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
            Request::Tools => super::tools::status(),
            Request::InstallTypescript => super::tools::install().await,
            Request::Jump(jump) => languages.request(self, jump).await,
        }
        .map_err(Failure::from)
    }
}

/// A CLI reveal pins the exact same version the viewer will read.
pub(crate) fn file_version(root: PathBuf, path: &str) -> crate::Result<Option<String>> {
    match Folder::new(root)?.snapshot(path) {
        Ok(file) => Ok(Some(file.version)),
        Err("tooLarge") => Ok(None),
        Err(_) => Err(Error::Invalid(
            "Choose a regular file in this checkout.".to_owned(),
        )),
    }
}

fn receive() -> crate::Result<Option<Vec<u8>>> {
    let mut input = io::stdin().lock();
    let mut count = [0; 4];
    if input.read(&mut count[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut count[1..])?;
    let len = u32::from_le_bytes(count) as usize;
    if !(1..=MAX_FRAME).contains(&len) {
        return Err(Error::Invalid("Invalid Code frame length.".into()));
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

fn answer(id: u64, result: Answer) -> crate::Result<()> {
    let mut bytes = match result {
        Ok(value) => serde_json::to_vec(&json!({"id": id, "result": value}))?,
        Err(Failure { code, detail }) => {
            let mut reply = json!({"id": id, "error": code});
            if !detail.is_empty() {
                reply["detail"] = Value::String(detail);
            }
            serde_json::to_vec(&reply)?
        }
    };
    if bytes.len() > MAX_FRAME {
        bytes = serde_json::to_vec(&json!({"id": id, "error": "tooLarge"}))?;
    }
    let mut output = io::stdout().lock();
    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
    output.write_all(&bytes)?;
    output.flush()?;
    Ok(())
}

pub(super) async fn serve(root: PathBuf) -> crate::Result<()> {
    let folder = Folder::new(root)?;
    let mut languages = Languages::default();
    loop {
        let mut reading = tokio::task::spawn_blocking(receive);
        let received = tokio::select! {
            result = &mut reading => result,
            () = languages.idle() => reading.await,
        };
        let Some(bytes) = received.map_err(io::Error::other)?? else {
            break;
        };
        let request: Value = serde_json::from_slice(&bytes)?;
        let Some(id) = request["id"].as_u64() else {
            answer(0, Err("invalid".into()))?;
            continue;
        };
        let reply = folder.request(&mut languages, &request);
        let result = if request["op"].as_str().is_some_and(super::git_write) {
            reply.await
        } else {
            tokio::time::timeout(Duration::from_secs(30), reply)
                .await
                .unwrap_or_else(|_| Err("busy".into()))
        };
        answer(id, result)?;
    }
    Ok(())
}
