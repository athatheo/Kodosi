use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

use rusqlite::{Connection, OpenFlags, OptionalExtension};

use super::{ConversationRef, Provider, decode};

pub(super) const MAX_DIRECTORY_ENTRIES: usize = 4_096;
const COPILOT_INDEX: &str = "session-store.db";
pub(super) const MAX_IDENTITY_BYTES: u64 = 16 * 1024;
pub(super) const MAX_CATALOG_BYTES: u64 = MAX_IDENTITY_BYTES * 2 + 1;

pub(super) fn canonical_directory(value: &str) -> Result<PathBuf, String> {
    let path = Path::new(value);
    if value.is_empty()
        || value.len() > 4_096
        || value.chars().any(char::is_control)
        || !path.is_absolute()
        || path.components().any(|part| part == Component::ParentDir)
    {
        return Err(
            "Working directory must be a bounded absolute path without parent traversal".to_owned(),
        );
    }
    let canonical = kodosi_os::fs::canonicalize(path)
        .map_err(|error| format!("Working directory unavailable: {error}"))?;
    if !canonical.is_dir() {
        return Err("Working directory is not a directory".to_owned());
    }
    Ok(canonical)
}

pub(super) fn conversation_id(value: &str) -> Result<String, String> {
    validate_conversation_id(value)?;
    Ok(value.to_owned())
}

pub(super) fn validate_conversation_id(value: &str) -> Result<(), String> {
    let id = uuid::Uuid::parse_str(value)
        .map_err(|_| "Conversation ID must be a canonical UUID".to_owned())?;
    if id.is_nil()
        || id
            .hyphenated()
            .encode_lower(&mut uuid::Uuid::encode_buffer())
            != value
    {
        return Err("Conversation ID must be a canonical nonzero UUID".to_owned());
    }
    Ok(())
}

pub(super) fn encoded_claude_directory(directory: &Path) -> Result<String, String> {
    let value = directory
        .to_str()
        .ok_or_else(|| "Working directory must be UTF-8".to_owned())?;
    let mut encoded = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            encoded.push(character);
        } else {
            encoded.extend(std::iter::repeat_n('-', character.len_utf16()));
        }
    }
    Ok(encoded)
}

fn provider_home(provider: Provider) -> Result<(&'static str, &'static str), String> {
    provider
        .agent()
        .home()
        .ok_or_else(|| "This agent keeps no conversations".to_owned())
}

pub(super) fn provider_root(home: &Path, provider: Provider) -> Result<PathBuf, String> {
    let (_, variable) = provider_home(provider)?;
    resolve_provider_root(home, provider, std::env::var_os(variable).as_deref())
}

pub(super) fn resolve_provider_root(
    home: &Path,
    provider: Provider,
    configured: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, String> {
    let (folder, _) = provider_home(provider)?;
    let root = configured
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(folder), PathBuf::from);
    let value = root.to_str().ok_or("Provider root must be UTF-8")?;
    if !root.is_absolute()
        || value.len() > 4096
        || value.chars().any(char::is_control)
        || root.components().any(|part| part == Component::ParentDir)
    {
        return Err(
            "Provider root must be a bounded absolute path without parent traversal".to_owned(),
        );
    }
    Ok(root)
}

pub(super) fn transcript_root(root: &Path, provider: Provider) -> PathBuf {
    root.join(match provider {
        Provider::Claude => "projects",
        Provider::Copilot => "session-state",
    })
}

pub(super) fn open_directory(root: &Path, name: &str) -> Result<File, String> {
    let root = kodosi_os::fs::open_dir(root)
        .map_err(|error| format!("Provider history unavailable: {error}"))?;
    kodosi_os::fs::open_dir_beneath(&root, name)
        .map_err(|error| format!("Provider history directory unavailable: {error}"))
}

pub(super) fn open_file(directory: &File, name: &str) -> Result<File, String> {
    kodosi_os::fs::open_file_beneath(directory, name)
        .map_err(|error| format!("Provider file unavailable: {error}"))
}

pub(super) fn conversation_file(
    state_root: &Path,
    provider: Provider,
    directory: &Path,
    id: &str,
) -> Result<File, String> {
    let root = transcript_root(state_root, provider);
    match provider {
        Provider::Claude => {
            let project = open_directory(&root, &encoded_claude_directory(directory)?)?;
            let mut file = open_file(&project, &format!("{id}.jsonl"))?;
            let cwd = claude_directory(&mut file, MAX_IDENTITY_BYTES)?;
            if cwd.as_deref() != Some(directory) {
                return Err(
                    "Claude conversation does not belong to this working directory".to_owned(),
                );
            }
            file.rewind().map_err(|error| error.to_string())?;
            Ok(file)
        }
        Provider::Copilot => {
            let session = open_directory(&root, id)?;
            let stored = copilot_directory(state_root, id)?;
            if canonical_directory(&stored)? != directory {
                return Err(
                    "Copilot conversation does not belong to this working directory".to_owned(),
                );
            }
            open_file(&session, "events.jsonl")
        }
    }
}

pub(super) fn claude_directory(file: &mut File, maximum: u64) -> Result<Option<PathBuf>, String> {
    let mut bytes = Vec::new();
    file.take(maximum)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read conversation identity: {error}"))?;
    claude_directory_from_bytes(&bytes)
}

fn claude_directory_from_bytes(bytes: &[u8]) -> Result<Option<PathBuf>, String> {
    for line in bytes.split(|byte| *byte == b'\n').take(32) {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        if let Some(cwd) = value.get("cwd").and_then(serde_json::Value::as_str) {
            return canonical_directory(cwd).map(Some);
        }
    }
    Ok(None)
}

pub(super) fn claude_conversation(file: &mut File, id: &str) -> Option<ConversationRef> {
    let metadata = file.metadata().ok()?;
    let split = metadata.len() > MAX_CATALOG_BYTES;
    let mut head = Vec::new();
    let head_bytes = if split {
        MAX_IDENTITY_BYTES
    } else {
        metadata.len()
    };
    file.take(head_bytes).read_to_end(&mut head).ok()?;
    let directory =
        claude_directory_from_bytes(&head[..head.len().min(MAX_IDENTITY_BYTES as usize)])
            .ok()??;
    let mut tail = Vec::new();
    if split {
        // Claude appends title changes. The extra byte lets us skip a partial JSONL record.
        file.seek(SeekFrom::Start(metadata.len() - MAX_IDENTITY_BYTES - 1))
            .ok()?;
        file.take(MAX_IDENTITY_BYTES + 1)
            .read_to_end(&mut tail)
            .ok()?;
    }

    let (mut custom, mut automatic, mut summary, mut prompt) = (None, None, None, None);
    let newline = |byte: &u8| *byte == b'\n';
    for line in head.split(newline).chain(tail.split(newline).skip(1)) {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        let label = |key| {
            value
                .get(key)
                .and_then(serde_json::Value::as_str)
                .and_then(claude_label)
        };
        if let Some(name) = label("customTitle") {
            custom = Some(name);
        }
        if let Some(name) = label("aiTitle") {
            automatic = Some(name);
        }
        if let Some(name) = label("summary") {
            summary = Some(name);
        }
        if prompt.is_none()
            && value["type"] == "user"
            && value["isMeta"] != true
            && let Some(text) = decode::claude_user_text(&value)
        {
            let words = text.trim_start();
            if !words.starts_with("<command-name>") && !words.starts_with("<command-message>") {
                prompt = claude_label(words);
            }
        }
    }
    Some(ConversationRef {
        provider: Provider::Claude,
        native_conversation_id: id.to_owned(),
        working_directory: directory.to_string_lossy().into_owned(),
        title: custom.or(automatic).or(summary).or(prompt),
        created_at: metadata.created().ok().and_then(timestamp),
        updated_at: metadata.modified().ok().and_then(timestamp),
    })
}

fn claude_label(text: &str) -> Option<String> {
    let title = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        None
    } else {
        Some(title.chars().take(160).collect())
    }
}

pub(super) fn copilot_index(state_root: &Path) -> Result<Option<Connection>, String> {
    let made = state_root
        .join(COPILOT_INDEX)
        .try_exists()
        .map_err(|error| error.to_string())?;
    made.then(|| copilot_database(state_root)).transpose()
}

pub(super) fn copilot_database(state_root: &Path) -> Result<Connection, String> {
    let path = state_root.join(COPILOT_INDEX);
    let metadata = std::fs::symlink_metadata(&path)
        .map_err(|error| format!("Copilot index unavailable: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("Copilot index must be a regular non-symlink file".to_owned());
    }
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE,
    )
    .map_err(|error| format!("Could not open Copilot index: {error}"))?;
    connection
        .busy_timeout(std::time::Duration::from_millis(250))
        .map_err(|error| error.to_string())?;
    connection
        .execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF;")
        .map_err(|error| error.to_string())?;
    let columns = connection
        .prepare("SELECT name FROM pragma_table_info('sessions')")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|error| format!("Could not inspect Copilot index: {error}"))?;
    if !["id", "cwd", "summary", "created_at", "updated_at"]
        .iter()
        .all(|required| columns.iter().any(|column| column == required))
    {
        return Err("Copilot index is missing required conversation columns".to_owned());
    }
    Ok(connection)
}

fn copilot_directory(state_root: &Path, id: &str) -> Result<String, String> {
    let connection = copilot_database(state_root)?;
    let directory: Option<String> = connection.query_row(
        "SELECT CASE WHEN length(CAST(cwd AS BLOB)) BETWEEN 1 AND 4096 THEN cwd ELSE NULL END FROM sessions WHERE id = ? LIMIT 1",
        [id], |row| row.get(0),
    ).optional().map_err(|error| format!("Could not read Copilot conversation index: {error}"))?.flatten();
    directory.ok_or_else(|| {
        "Copilot conversation is not indexed with a valid working directory".to_owned()
    })
}

pub(super) fn bounded(label: &str, value: usize, maximum: usize) -> Result<usize, String> {
    if value == 0 || value > maximum {
        return Err(format!("{label} must be between 1 and {maximum}"));
    }
    Ok(value)
}

pub(super) fn timestamp(value: SystemTime) -> Option<String> {
    time::UtcDateTime::from(value)
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}
