use std::{fs, path::Path, time::SystemTime};

use super::{
    ConversationListPage, ConversationRef, Provider,
    page::{self, Page},
    storage,
};

pub(super) fn discover(
    state_root: &Path,
    provider: Provider,
    cursor: Option<&str>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationListPage, String> {
    let limit = storage::bounded("limit", limit.unwrap_or(30), 100)?;
    let budget = storage::bounded("maxBytes", max_bytes.unwrap_or(128 * 1024), 512 * 1024)?;
    match provider {
        Provider::Copilot => copilot(state_root, cursor, limit, budget),
        Provider::Claude => claude(state_root, cursor, limit, budget),
    }
}

fn copilot(
    state_root: &Path,
    cursor: Option<&str>,
    limit: usize,
    budget: usize,
) -> Result<ConversationListPage, String> {
    let Some(connection) = storage::copilot_index(state_root)? else {
        return Ok(ConversationListPage::default());
    };
    let cursor = page::after(cursor, Provider::Copilot)?;
    let anchor = if let Some(id) = cursor {
        Some(
            connection
                .query_row(
                    "SELECT COALESCE(updated_at,created_at,'') FROM sessions WHERE id = ?",
                    [id],
                    |row| row.get::<_, String>(0),
                )
                .map_err(|_| "History changed; reload the list".to_owned())?,
        )
    } else {
        None
    };
    let mut statement = connection.prepare("SELECT id, substr(cwd,1,4096), substr(summary,1,1024), substr(created_at,1,128), substr(updated_at,1,128) FROM sessions WHERE cwd IS NOT NULL AND (?1 IS NULL OR COALESCE(updated_at,created_at,'') < ?1 OR (COALESCE(updated_at,created_at,'') = ?1 AND id > ?2)) ORDER BY COALESCE(updated_at,created_at,'') DESC, id ASC LIMIT ?3").map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(
            rusqlite::params![
                anchor,
                cursor,
                i64::try_from(limit + 1).map_err(|error| error.to_string())?
            ],
            |row| {
                Ok(ConversationRef {
                    provider: Provider::Copilot,
                    native_conversation_id: row.get(0)?,
                    working_directory: row.get(1)?,
                    title: row.get(2)?,
                    created_at: row.get(3)?,
                    updated_at: row.get(4)?,
                })
            },
        )
        .map_err(|error| error.to_string())?;
    let mut page = Page::new(budget);
    let mut more = false;
    let mut last = None;
    for (consumed, row) in rows.enumerate() {
        if consumed == limit {
            more = true;
            break;
        }
        let item = row.map_err(|error| error.to_string())?;
        if storage::conversation_id(&item.native_conversation_id).is_err() {
            if !page::is_copilot_id(&item.native_conversation_id) {
                return Err("Conversation index contains an invalid identifier".into());
            }
            last = Some(item.native_conversation_id);
            continue;
        }
        let id = item.native_conversation_id.clone();
        if !page.add(item)? {
            more = true;
            break;
        }
        last = Some(id);
    }
    Ok(page.end(Provider::Copilot, last.as_deref().filter(|_| more)))
}

fn claude(
    state_root: &Path,
    cursor: Option<&str>,
    limit: usize,
    budget: usize,
) -> Result<ConversationListPage, String> {
    let root = storage::transcript_root(state_root, Provider::Claude);
    let projects = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ConversationListPage::default());
        }
        Err(error) => return Err(error.to_string()),
    };
    let mut files = Vec::new();
    for (index, project) in projects.enumerate() {
        if index >= storage::MAX_DIRECTORY_ENTRIES {
            return Err("Too many history folders; choose a folder".into());
        }
        let project = project.map_err(|error| error.to_string())?;
        if !project
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            continue;
        }
        let name = project.file_name();
        let Some(project_name) = name.to_str() else {
            continue;
        };
        for (index, entry) in fs::read_dir(project.path())
            .map_err(|error| error.to_string())?
            .enumerate()
        {
            if index >= storage::MAX_DIRECTORY_ENTRIES || files.len() >= 20_000 {
                return Err("Too many history files; choose a folder".into());
            }
            let entry = entry.map_err(|error| error.to_string())?;
            if !entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_file()
            {
                continue;
            }
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".jsonl")) else {
                continue;
            };
            if storage::conversation_id(id).is_err() {
                continue;
            }
            let metadata = entry.metadata().map_err(|error| error.to_string())?;
            files.push((
                metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                project_name.to_owned(),
                id.to_owned(),
            ));
        }
    }
    files.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.2.cmp(&right.2)));
    let start = match page::after(cursor, Provider::Claude)? {
        None => 0,
        Some(id) => files
            .iter()
            .position(|file| file.2 == id)
            .map(|index| index + 1)
            .ok_or("History changed; reload the list")?,
    };
    let mut page = Page::new(budget);
    let mut consumed = start;
    for (_, project, id) in files.iter().skip(start).take(128) {
        let project = storage::open_directory(&root, project)?;
        let mut file = storage::open_file(&project, &format!("{id}.jsonl"))?;
        if let Some(item) = storage::claude_conversation(&mut file, id)
            && !page.add(item)?
        {
            break;
        }
        consumed += 1;
        if page.len() >= limit {
            break;
        }
    }
    let last = (consumed < files.len())
        .then(|| consumed.checked_sub(1))
        .flatten()
        .map(|last| files[last].2.as_str());
    Ok(page.end(Provider::Claude, last))
}
