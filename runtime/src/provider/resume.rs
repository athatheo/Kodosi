use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use super::{Provider, storage};

const MAX_CLAUDE_STATE_BYTES: u64 = 256 * 1024;
const CLAUDE_TAIL_BYTES: u64 = 1024 * 1024;
const MAX_COPILOT_HEAD_BYTES: u64 = 64 * 1024;
const MAX_COPILOT_TAIL_BYTES: u64 = 1024 * 1024;

pub(super) fn ensure_inactive(
    state_root: &Path,
    provider: Provider,
    directory: &Path,
    id: &str,
    file: File,
) -> Result<(), String> {
    match provider {
        Provider::Claude => claude_inactive(state_root, directory, id),
        Provider::Copilot => {
            let conversation =
                storage::open_directory(&storage::transcript_root(state_root, provider), id)?;
            copilot_inactive(directory, file, &conversation)
        }
    }
}

fn claude_inactive(state_root: &Path, directory: &Path, id: &str) -> Result<(), String> {
    for record in claude_records(state_root)? {
        let record = record?;
        if record.conversation() != Some(id) {
            continue;
        }
        let cwd = record
            .text("cwd")
            .ok_or_else(|| "Claude activity record has no working directory".to_owned())?;
        if storage::canonical_directory(cwd)? != directory {
            return Err("Claude activity record belongs to another working directory".to_owned());
        }
        let pid = record
            .pid()
            .ok_or_else(|| "Claude conversation activity is unknown".to_owned())?;
        if kodosi_os::process::is_running(pid) {
            return Err(
                "Claude conversation may already be open; close it before resuming".to_owned(),
            );
        }
    }
    Ok(())
}

pub(super) fn claude_conversation(state_root: &Path, group: u32) -> Option<String> {
    claude_records(state_root)
        .ok()?
        .filter_map(Result::ok)
        .find_map(|record| {
            let pid = record.pid()?;
            (pid == group || kodosi_pty::process_group(pid) == Some(group))
                .then(|| record.conversation())
                .flatten()
                .and_then(|id| storage::conversation_id(id).ok())
        })
}

pub(super) fn claude_continuation(state_root: &Path, folder: &Path, id: &str) -> Option<String> {
    let folder = storage::canonical_directory(folder.to_str()?).ok()?;
    let mut file = storage::conversation_file(state_root, Provider::Claude, &folder, id).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(CLAUDE_TAIL_BYTES)))
        .ok()?;
    let mut tail = Vec::new();
    file.take(CLAUDE_TAIL_BYTES).read_to_end(&mut tail).ok()?;
    for line in tail.split(|byte| *byte == b'\n').rev() {
        let Ok(record) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        match record.get("type").and_then(serde_json::Value::as_str) {
            Some("continued-in") => {
                return record
                    .get("continuedInSessionId")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|id| storage::conversation_id(id).ok());
            }
            Some("user" | "assistant") => return None,
            _ => {}
        }
    }
    None
}

pub(super) fn claude_job(state_root: &Path, id: &str) -> bool {
    claude_records(state_root).is_ok_and(|mut records| {
        records.any(|record| {
            record.is_ok_and(|record| {
                record.conversation() == Some(id)
                    && record
                        .text("kind")
                        .is_some_and(|kind| kind != "interactive")
                    && record.pid().is_some_and(kodosi_os::process::is_running)
            })
        })
    })
}

/// A record that Claude Code keeps of one of its programs while it runs, in `sessions`: its
/// process, its folder and the conversation that it holds.
struct ClaudeRecord(serde_json::Value);

impl ClaudeRecord {
    fn text(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(serde_json::Value::as_str)
    }

    fn conversation(&self) -> Option<&str> {
        self.text("sessionId").or_else(|| self.text("session_id"))
    }

    fn pid(&self) -> Option<u32> {
        self.0
            .get("pid")
            .and_then(serde_json::Value::as_u64)
            .and_then(|pid| u32::try_from(pid).ok())
            .filter(|pid| *pid != 0)
    }
}

/// Claude Code's records of its programs. A check before a resume refuses when it cannot read
/// every record, and a search for a conversation reads those that it can, so a record that cannot
/// be read, or one past the most that Kodosi reads, comes as an error.
fn claude_records(
    state_root: &Path,
) -> Result<impl Iterator<Item = Result<ClaudeRecord, String>>, String> {
    let root = state_root.join("sessions");
    let listed = match std::fs::read_dir(&root) {
        Ok(entries) => {
            let directory = kodosi_os::fs::open_dir(&root).map_err(|error| error.to_string())?;
            Some((entries, directory))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(format!(
                "Could not inspect Claude conversation activity: {error}"
            ));
        }
    };
    Ok(listed.into_iter().flat_map(|(entries, directory)| {
        entries
            .take(storage::MAX_DIRECTORY_ENTRIES + 1)
            .enumerate()
            .filter_map(move |(index, entry)| {
                if index == storage::MAX_DIRECTORY_ENTRIES {
                    return Some(Err(
                        "Claude conversation activity exceeds its entry limit".to_owned()
                    ));
                }
                let name = match entry {
                    Ok(entry) => entry.file_name(),
                    Err(error) => return Some(Err(error.to_string())),
                };
                let name = name.to_str().filter(|name| is_record(name))?;
                Some(claude_record(&directory, name).map(ClaudeRecord))
            })
    }))
}

fn is_record(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
}

pub(super) fn copilot_conversation(state_root: &Path, group: u32) -> Option<String> {
    let root = storage::transcript_root(state_root, Provider::Copilot);
    std::fs::read_dir(root)
        .ok()?
        .take(storage::MAX_DIRECTORY_ENTRIES)
        .filter_map(Result::ok)
        .filter_map(|conversation| {
            let id = storage::conversation_id(conversation.file_name().to_str()?).ok()?;
            let entered = std::fs::read_dir(conversation.path())
                .ok()?
                .take(storage::MAX_DIRECTORY_ENTRIES)
                .filter_map(Result::ok)
                .filter(|entry| {
                    copilot_lock(&entry.file_name()).is_some_and(|pid| {
                        pid == group || kodosi_pty::process_group(pid) == Some(group)
                    })
                })
                .filter_map(|lock| lock.metadata().ok()?.modified().ok())
                .max()?;
            let written = std::fs::metadata(conversation.path().join("events.jsonl"))
                .and_then(|events| events.modified())
                .map_or(entered, |written| written.max(entered));
            Some((written, id))
        })
        .max_by_key(|(written, _)| *written)
        .map(|(_, id)| id)
}

fn copilot_lock(name: &std::ffi::OsStr) -> Option<u32> {
    name.to_str()?
        .strip_circumfix("inuse.", ".lock")?
        .parse()
        .ok()
        .filter(|pid| *pid != 0)
}

fn claude_record(root: &File, name: &str) -> Result<serde_json::Value, String> {
    let mut file = storage::open_file(root, name)?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_CLAUDE_STATE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_CLAUDE_STATE_BYTES {
        return Err("Claude activity record exceeds its byte limit".to_owned());
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("Could not read Claude conversation activity: {error}"))
}

fn copilot_inactive(directory: &Path, mut file: File, conversation: &File) -> Result<(), String> {
    let mut head = Vec::new();
    (&mut file)
        .take(MAX_COPILOT_HEAD_BYTES)
        .read_to_end(&mut head)
        .map_err(|error| error.to_string())?;
    let cwd = head
        .split(|byte| *byte == b'\n')
        .take(50)
        .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
        .find(|value| {
            value.get("type").and_then(serde_json::Value::as_str) == Some("session.start")
        })
        .and_then(|value| {
            value
                .pointer("/data/context/cwd")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .or_else(|| copilot_workspace_directory(conversation))
        .ok_or_else(|| "Copilot conversation activity has no working directory".to_owned())?;
    if storage::canonical_directory(&cwd)? != directory {
        return Err("Copilot activity record belongs to another working directory".to_owned());
    }
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    let start = length.saturating_sub(MAX_COPILOT_TAIL_BYTES);
    file.seek(SeekFrom::Start(start))
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_COPILOT_TAIL_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    let aligned = if start == 0 {
        bytes.as_slice()
    } else if let Some(newline) = bytes.iter().position(|byte| *byte == b'\n') {
        &bytes[newline + 1..]
    } else {
        return Err("Copilot activity record exceeds its byte limit".to_owned());
    };
    let mut shutdown = false;
    for line in aligned.split(|byte| *byte == b'\n') {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else {
            shutdown = false;
            continue;
        };
        shutdown =
            value.get("type").and_then(serde_json::Value::as_str) == Some("session.shutdown");
    }
    if !shutdown {
        return Err("Copilot conversation may still be open; close it before resuming".to_owned());
    }
    Ok(())
}

fn copilot_workspace_directory(conversation: &File) -> Option<String> {
    let file = storage::open_file(conversation, "workspace.yaml").ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_COPILOT_HEAD_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_COPILOT_HEAD_BYTES {
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    text.lines().take(40).find_map(|line| {
        let cwd = line
            .trim()
            .strip_prefix("cwd:")?
            .trim()
            .trim_matches(['\"', '\'']);
        (!cwd.is_empty()).then(|| cwd.to_owned())
    })
}
