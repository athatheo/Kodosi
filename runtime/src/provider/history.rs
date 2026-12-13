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
        Provider::Copilot => copilot(state_root, None, cursor, limit, budget),
        Provider::Claude => claude(state_root, cursor, limit, budget),
    }
}

pub(super) fn copilot(
    state_root: &Path,
    directory: Option<&Path>,
    cursor: Option<&str>,
    limit: usize,
    budget: usize,
) -> Result<ConversationListPage, String> {
    let cursor = page::after(cursor, Provider::Copilot)?;
    let Some(mut connection) = storage::copilot_index(state_root)? else {
        if cursor.is_some() {
            return Err("History changed; reload the list".into());
        }
        return Ok(ConversationListPage::default());
    };
    let root = storage::transcript_root(state_root, Provider::Copilot);
    let transcripts = match kodosi_os::fs::open_dir(&root) {
        Ok(root) => root,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && cursor.is_none() => {
            return Ok(ConversationListPage::default());
        }
        Err(error) => return Err(format!("Copilot history unavailable: {error}")),
    };

    // Read the cursor and its page from one snapshot. Use the same effective
    // timestamp in both views, including sessions that have never been updated.
    let directory = directory.map(Path::to_string_lossy);
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let anchor = cursor
        .map(|id| {
            transaction.query_row(
                "SELECT COALESCE(updated_at, created_at, '') FROM sessions
                 WHERE id = ?1 AND (?2 IS NULL OR cwd = ?2)",
                rusqlite::params![id, directory],
                |row| row.get::<_, String>(0),
            )
        })
        .transpose()
        .map_err(|_| "History changed; reload the list")?;

    // Keep summaries out of the sort. A page can be tiny even when the index
    // has thousands of long titles and references to deleted transcripts.
    let without_rowid = transaction
        .query_row(
            "SELECT wr FROM pragma_table_list('sessions') WHERE schema = 'main'",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|error| error.to_string())?;
    // Row IDs stay within this snapshot. Fall back to the session ID when
    // the table has no row IDs.
    let key = if without_rowid { "id" } else { "_rowid_" };
    let mut candidates = transaction
        .prepare(&format!(
            "SELECT id, {key}
             FROM sessions
             WHERE (?1 IS NULL OR cwd = ?1)
               AND octet_length(cwd) BETWEEN 1 AND 4096
               AND octet_length(id) = 36
               AND (?2 IS NULL OR COALESCE(updated_at, created_at, '') < ?2
                    OR (COALESCE(updated_at, created_at, '') = ?2 AND id > ?3))
             ORDER BY COALESCE(updated_at, created_at, '') DESC, id ASC
             LIMIT ?4"
        ))
        .map_err(|error| format!("Could not query Copilot conversations: {error}"))?;
    let rows = candidates
        .query_map(
            rusqlite::params![
                directory,
                anchor,
                cursor,
                storage::MAX_DIRECTORY_ENTRIES as i64 + 1
            ],
            |row| row.try_into(),
        )
        .map_err(|error| error.to_string())?;
    let mut details = transaction
        .prepare(&format!(
            "SELECT cwd, substr(summary, 1, 1024), substr(created_at, 1, 128), substr(updated_at, 1, 128)
             FROM sessions WHERE {key} = ?1 AND id = ?2 AND (?3 IS NULL OR cwd = ?3)"
        ))
        .map_err(|error| error.to_string())?;

    // Only a readable transcript counts as lookahead for the next page.
    let mut page = Page::new(budget);
    for (index, row) in rows.enumerate() {
        if index >= storage::MAX_DIRECTORY_ENTRIES {
            return Err("Copilot conversation index exceeds its entry limit".into());
        }
        let (id, key): (String, rusqlite::types::Value) = row.map_err(|error| error.to_string())?;
        if storage::validate_conversation_id(&id).is_err()
            || kodosi_os::fs::open_dir_beneath(&transcripts, &id)
                .and_then(|session| kodosi_os::fs::open_file_beneath(&session, "events.jsonl"))
                .is_err()
        {
            continue;
        }
        if page.len() == limit {
            return Ok(page.more(Provider::Copilot));
        }
        let (working_directory, title, created_at, updated_at) = details
            .query_row(rusqlite::params![key, id, directory], |row| row.try_into())
            .map_err(|error| error.to_string())?;
        let mut item = ConversationRef {
            provider: Provider::Copilot,
            native_conversation_id: id,
            working_directory,
            title,
            created_at,
            updated_at,
        };
        if let Some(title) = &mut item.title {
            title.truncate(title.floor_char_boundary(1024));
        }
        if !page.add(item)? {
            return Ok(page.more(Provider::Copilot));
        }
    }
    Ok(page.end(Provider::Copilot, None))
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
            if storage::validate_conversation_id(id).is_err() {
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
