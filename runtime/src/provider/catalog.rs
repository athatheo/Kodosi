use std::{fs, path::Path, time::SystemTime};

use super::{
    ConversationListPage, ConversationRef, Provider,
    page::{self, Page},
    storage,
};

const MAX_SCAN_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PAGE_BYTES: usize = 512 * 1024;
const MAX_TITLE_BYTES: usize = 1_024;

pub(super) fn discover(
    state_root: &Path,
    provider: Provider,
    directory: &Path,
    cursor: Option<&str>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationListPage, String> {
    let limit = storage::bounded("limit", limit.unwrap_or(50), 100)?;
    let max_bytes = storage::bounded("maxBytes", max_bytes.unwrap_or(128 * 1024), MAX_PAGE_BYTES)?;
    if provider == Provider::Claude {
        return claude_page(state_root, directory, cursor, limit, max_bytes);
    }
    let mut items = copilot(state_root, directory)?;
    items.sort_by(|left, right| {
        right
            .updated_at
            .cmp(&left.updated_at)
            .then_with(|| right.created_at.cmp(&left.created_at))
            .then_with(|| {
                left.native_conversation_id
                    .cmp(&right.native_conversation_id)
            })
    });
    paginate(&items, provider, cursor, limit, max_bytes)
}

fn claude_page(
    state_root: &Path,
    directory: &Path,
    cursor: Option<&str>,
    limit: usize,
    max_bytes: usize,
) -> Result<ConversationListPage, String> {
    let root = storage::transcript_root(state_root, Provider::Claude);
    let project_name = storage::encoded_claude_directory(directory)?;
    let project_path = root.join(&project_name);
    let entries = match fs::read_dir(&project_path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if page::after(cursor, Provider::Claude)?.is_some() {
                return Err("Conversation cursor no longer exists; refresh the list".to_owned());
            }
            return Ok(Page::new(max_bytes).end(Provider::Claude, None));
        }
        Err(error) => return Err(format!("Could not list Claude conversations: {error}")),
    };
    let project = storage::open_directory(&root, &project_name)?;
    let mut files = Vec::new();
    for (index, entry) in entries.enumerate() {
        if index >= storage::MAX_DIRECTORY_ENTRIES {
            return Err("Claude conversation directory exceeds its entry limit".to_owned());
        }
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(id) = name.strip_suffix(".jsonl") else {
            continue;
        };
        if storage::conversation_id(id).is_err() {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        files.push((
            metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            metadata.created().unwrap_or(SystemTime::UNIX_EPOCH),
            id.to_owned(),
            name.to_owned(),
        ));
    }
    files.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| right.1.cmp(&left.1))
            .then_with(|| left.2.cmp(&right.2))
    });
    let start = match page::after(cursor, Provider::Claude)? {
        None => 0,
        Some(id) => files
            .iter()
            .position(|file| file.2 == id)
            .map(|index| index + 1)
            .ok_or_else(|| "Conversation cursor no longer exists; refresh the list".to_owned())?,
    };
    let mut page = Page::new(max_bytes);
    let mut scan_bytes = 0_u64;
    let mut last_id: Option<String> = None;
    let mut has_more = false;
    for (_, _, id, name) in files.iter().skip(start) {
        let Ok(mut file) = storage::open_file(&project, name) else {
            continue;
        };
        let length = file.metadata().map_err(|error| error.to_string())?.len();
        scan_bytes += length.min(storage::MAX_IDENTITY_BYTES);
        if scan_bytes > MAX_SCAN_BYTES {
            return Err("Claude conversation scan exceeds its byte limit".to_owned());
        }
        let Some(item) = storage::claude_conversation(&mut file, id)
            .filter(|item| Path::new(&item.working_directory) == directory)
        else {
            continue;
        };
        if page.len() >= limit {
            has_more = true;
            break;
        }
        if !page.add(item)? {
            has_more = true;
            break;
        }
        last_id = Some(id.clone());
    }
    Ok(page.end(
        Provider::Claude,
        has_more.then_some(last_id).flatten().as_deref(),
    ))
}

fn copilot(state_root: &Path, directory: &Path) -> Result<Vec<ConversationRef>, String> {
    let Some(connection) = storage::copilot_index(state_root)? else {
        return Ok(Vec::new());
    };
    let mut statement = connection.prepare(
        "SELECT substr(id, 1, 64), substr(summary, 1, 1024), substr(created_at, 1, 128), substr(updated_at, 1, 128)
         FROM sessions WHERE cwd = ? ORDER BY COALESCE(updated_at, created_at) DESC, id ASC LIMIT 4097",
    ).map_err(|error| format!("Could not query Copilot conversations: {error}"))?;
    let rows = statement
        .query_map([directory.to_string_lossy().as_ref()], |row| {
            Ok(ConversationRef {
                provider: Provider::Copilot,
                native_conversation_id: row.get(0)?,
                working_directory: directory.to_string_lossy().into_owned(),
                title: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
            })
        })
        .map_err(|error| format!("Could not read Copilot conversations: {error}"))?;
    let mut items = Vec::new();
    let root = storage::transcript_root(state_root, Provider::Copilot);
    for (index, row) in rows.enumerate() {
        if index >= storage::MAX_DIRECTORY_ENTRIES {
            return Err("Copilot conversation index exceeds its entry limit".to_owned());
        }
        let mut item = row.map_err(|error| error.to_string())?;
        if storage::conversation_id(&item.native_conversation_id).is_err() {
            continue;
        }
        let Ok(session) = storage::open_directory(&root, &item.native_conversation_id) else {
            continue;
        };
        if storage::open_file(&session, "events.jsonl").is_err() {
            continue;
        }
        if let Some(title) = &mut item.title {
            title.truncate(title.floor_char_boundary(MAX_TITLE_BYTES));
        }
        items.push(item);
    }
    Ok(items)
}

fn paginate(
    items: &[ConversationRef],
    provider: Provider,
    cursor: Option<&str>,
    limit: usize,
    max_bytes: usize,
) -> Result<ConversationListPage, String> {
    let start = match page::after(cursor, provider)? {
        None => 0,
        Some(id) => items
            .iter()
            .position(|item| item.native_conversation_id == id)
            .map(|index| index + 1)
            .ok_or_else(|| "Conversation cursor no longer exists; refresh the list".to_owned())?,
    };
    let mut page = Page::new(max_bytes);
    for item in items.iter().skip(start).take(limit) {
        if !page.add(item.clone())? {
            break;
        }
    }
    let shown = start + page.len();
    let last = (shown < items.len())
        .then(|| shown.checked_sub(1))
        .flatten()
        .map(|last| items[last].native_conversation_id.as_str());
    Ok(page.end(provider, last))
}
