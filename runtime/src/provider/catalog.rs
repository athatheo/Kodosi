use std::{fs, path::Path, time::SystemTime};

use super::{
    ConversationListPage, Provider, history,
    page::{self, Page},
    storage,
};

const MAX_SCAN_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PAGE_BYTES: usize = 512 * 1024;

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
    match provider {
        Provider::Claude => claude_page(state_root, directory, cursor, limit, max_bytes),
        Provider::Copilot => {
            history::copilot(state_root, Some(directory), cursor, limit, max_bytes)
        }
    }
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
        if storage::validate_conversation_id(id).is_err() {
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
    for (_, _, id, name) in files.iter().skip(start) {
        let Ok(mut file) = storage::open_file(&project, name) else {
            continue;
        };
        let length = file.metadata().map_err(|error| error.to_string())?.len();
        scan_bytes += length.min(storage::MAX_CATALOG_BYTES);
        if scan_bytes > MAX_SCAN_BYTES {
            return Err("Claude conversation scan exceeds its byte limit".to_owned());
        }
        let Some(item) = storage::claude_conversation(&mut file, id)
            .filter(|item| Path::new(&item.working_directory) == directory)
        else {
            continue;
        };
        if page.len() >= limit || !page.add(item)? {
            return Ok(page.more(Provider::Claude));
        }
    }
    Ok(page.end(Provider::Claude, None))
}
