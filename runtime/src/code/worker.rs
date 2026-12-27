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
use crate::{Error, canvas::CodeTarget};

mod files;
mod repository;
mod writing;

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

pub(super) type Answer = Result<Value, Failure>;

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
        #[serde(default)]
        recreate: bool,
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
    Jump(#[serde(borrow)] Jump<'a>),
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
            Request::Status => languages.while_idle(self.status()).await,
            Request::List { path } => self.list(path.unwrap_or_default()),
            Request::Search { query } => languages.while_idle(self.search(query)).await,
            Request::Version { path, staged } => {
                let version = languages.while_idle(self.file_token(path, staged)).await?;
                Ok(json!({"version": version}))
            }
            Request::Read { path } => self.read(path),
            Request::Save {
                path,
                version,
                text,
                recreate,
            } => {
                if recreate {
                    self.recreate(path, version, text)
                } else {
                    self.save(path, version, text)
                }
            }
            Request::Diff {
                path,
                staged,
                commit,
            } => languages.while_idle(self.diff(path, staged, commit)).await,
            Request::History { skip, head } => languages.while_idle(self.history(skip, head)).await,
            Request::Commit { commit } => languages.while_idle(self.commit(commit)).await,
            Request::Stage {
                path,
                index,
                version,
            } => {
                return languages
                    .while_idle(self.stage(path, index, Some(version)))
                    .await;
            }
            Request::Unstage { path, index } => {
                return languages.while_idle(self.stage(path, index, None)).await;
            }
            Request::CommitStaged { index, message } => {
                return languages
                    .while_idle(self.commit_staged(index, message))
                    .await;
            }
            Request::Jump(jump) => return languages.request(self, jump).await,
        }
        .map_err(Failure::from)
    }
}

/// Resolve the phrase locally. The canvas receives only the position and
/// snapshot version, so stale coordinates cannot point at unrelated text.
fn locate_text(target: &mut CodeTarget, source: &str, phrase: &str) -> crate::Result<()> {
    if phrase.is_empty() || phrase.contains(['\n', '\r']) {
        return Err(Error::Invalid(
            "Use nonempty text from a single line.".into(),
        ));
    }
    let mut found = None;
    for (index, line) in source.lines().enumerate() {
        let number = index as u32 + 1;
        if target.from.is_some_and(|from| number < from) {
            continue;
        }
        if target.to.is_some_and(|to| number > to) {
            break;
        }
        if let Some(offset) = line.find(phrase) {
            // rfind also detects overlapping matches on the same line.
            if found.is_some() || line.rfind(phrase) != Some(offset) {
                return Err(Error::Invalid(
                    "That text occurs more than once. Narrow the search with --lines or include more text.".into(),
                ));
            }
            found = Some((number, line[..offset].encode_utf16().count() as u32));
        }
    }
    let (number, start) = found.ok_or_else(|| {
        Error::Invalid("No exact match. Check the text, capitalization and line range.".into())
    })?;
    target.from = Some(number);
    target.to = Some(number);
    target.start_column = Some(start);
    target.end_column = Some(start + phrase.encode_utf16().count() as u32);
    Ok(())
}

/// Run in the CLI process before publishing. Use the same checkout rules,
/// version and patch as the viewer without doing repository work on its host.
pub(crate) async fn prepare_reveal(
    target: &mut CodeTarget,
    phrase: Option<&str>,
) -> crate::Result<()> {
    if target.kind == "open" {
        return Ok(());
    }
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
        if let Some(phrase) = phrase {
            locate_text(target, text, phrase)?;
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

fn receive() -> crate::Result<Option<(Vec<u8>, bool)>> {
    let mut input = io::stdin().lock();
    let mut count = [0; 4];
    if input.read(&mut count[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut count[1..])?;
    let header = u32::from_le_bytes(count);
    let len = (header & !DURING_COMMIT) as usize;
    if !(1..=MAX_FRAME).contains(&len) {
        return Err(Error::Invalid("Invalid Code frame length.".into()));
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(Some((bytes, header & DURING_COMMIT != 0)))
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
    // The host keeps this pipe open through an in-flight write, even if the
    // last viewer leaves. Reading ahead detects an actual host exit mid-hook.
    let gone = folder.host_gone.clone();
    let (sender, mut inbox) = tokio::sync::mpsc::channel(1);
    let reader = tokio::task::spawn_blocking(move || -> crate::Result<()> {
        let _on_exit = gone.drop_guard();
        while let Some(bytes) = receive()? {
            if sender.blocking_send(bytes).is_err() {
                break;
            }
        }
        Ok(())
    });
    let mut languages = Languages::default();
    while let Some((bytes, committing)) = languages.while_idle(inbox.recv()).await {
        let request: Value = serde_json::from_slice(&bytes)?;
        let Some(id) = request["id"].as_u64() else {
            answer(0, Err("invalid".into()))?;
            continue;
        };
        let reply = folder.request(&mut languages, &request);
        let mut result = if request["op"]
            .as_str()
            .is_some_and(|op| Operation::of(op).git_write())
        {
            reply.await
        } else {
            // Navigation has its own 90 s deadline. Give it time to close
            // the document and keep its index before abandoning a stuck pipe.
            let seconds = if request["op"] == "jump" { 105 } else { 30 };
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
                Some("read") => value["editable"] = json!(false),
                _ => (),
            }
            value["committing"] = json!(true);
        }
        answer(id, result)?;
    }
    reader.await.map_err(io::Error::other)?
}
