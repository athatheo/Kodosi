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
use crate::{Error, canvas::CodeTarget};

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
    Status,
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
            Request::Status => self.status().await,
            Request::List { path } => self.list(path.unwrap_or_default()),
            Request::Search { query } => self.search(query).await,
            Request::Version { path, staged } => {
                let version = self.file_token(path, staged).await?;
                Ok(json!({"version": version}))
            }
            Request::Read { path } => self.read(path),
            Request::Save {
                path,
                version,
                text,
            } => self.save(path, version, text),
            Request::Diff {
                path,
                staged,
                commit,
            } => self.diff(path, staged, commit).await,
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
            Request::Tools => super::tools::status(),
            Request::InstallTypescript => super::tools::install().await,
            Request::Jump(jump) => languages.request(self, jump).await,
        }
        .map_err(Failure::from)
    }
}

/// Run in the CLI process before publishing. Use the same checkout rules,
/// version and patch as the viewer without doing repository work on its host.
pub(crate) async fn prepare_reveal(target: &mut CodeTarget) -> crate::Result<()> {
    let folder = Folder::new(PathBuf::from(&target.root))?;
    let Some(path) = target.path.as_deref() else {
        if target.commit.is_none()
            && !folder
                .has_changes(target.staged)
                .await
                .map_err(reveal_error)?
        {
            return Err(Error::Invalid(
                if target.staged {
                    "There are no staged changes to show."
                } else {
                    "There are no unstaged changes to show. Use --staged for staged changes."
                }
                .to_owned(),
            ));
        }
        return Ok(());
    };
    if target.kind == "file" {
        let file = folder.snapshot(path).map_err(reveal_error)?;
        let text = files::source(&file.bytes).map_err(reveal_error)?;
        if let Some(to) = target.to {
            let count = text.lines().count();
            if to as usize > count {
                return Err(Error::Invalid(format!(
                    "Line {to} is outside this file. Check --lines or omit it to open the file."
                )));
            }
        }
        target.version = Some(file.version);
        return Ok(());
    }
    let diff = folder
        .diff(path, target.staged, target.commit.as_deref())
        .await
        .map_err(reveal_error)?;
    let patch = diff["patch"].as_str().unwrap_or_default();
    if patch.is_empty() {
        let message = if target.commit.is_some() {
            "This commit has no changes for that path. Check --path or omit it to show the commit."
        } else if target.staged {
            "This file has no staged changes. Omit --staged to show unstaged changes."
        } else {
            "This file has no unstaged changes. Use --staged for staged changes or kodosi ide file to show the file."
        };
        return Err(Error::Invalid(message.to_owned()));
    }
    if let Some((from, to)) = target.from.zip(target.to) {
        let side = target.side.as_deref().unwrap_or("new");
        if diff["truncated"] == true || !repository::contains_range(patch, side, from, to) {
            return Err(Error::Invalid(format!(
                "Choose lines in one visible hunk on the {side} side. Check --side and --lines or omit --lines to show the diff."
            )));
        }
    }
    target.version = diff["version"]
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Ok(())
}

fn reveal_error(code: &str) -> Error {
    let message = match code {
        "busy" => return Error::Busy,
        "tooLarge" => "This file is too large to open in Code.",
        "binary" => "Choose a UTF-8 text file.",
        "changed" => "The file changed. Check the lines and try again.",
        "git" => "Git could not read these changes. Check the checkout and path.",
        _ => "Choose a regular file in this checkout.",
    };
    Error::Invalid(message.to_owned())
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
