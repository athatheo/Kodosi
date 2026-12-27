use std::{
    collections::BTreeSet,
    fs::File,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io::{self, Read as _, Write as _},
};

use kodosi_os::fs;
use same_file::Handle;
use serde::Serialize;
use serde_json::json;

use super::{Folder, Reply};
use crate::hex::sha256_hex;

pub(super) const FILE_BYTES: usize = 2 * 1024 * 1024;
const EDIT_BYTES: usize = 1024 * 1024;
const DIRECTORY_ENTRIES: usize = 2_000;
/// What is read of one folder before its first entries are chosen.
const DIRECTORY_READ: usize = 100_000;
const SEARCH_ENTRIES: usize = 20_000;
/// How much of a checkout's file names one search reads: about a million
/// files. They pass through one at a time and only the best matches are kept.
const NAMES_BYTES: usize = 64 * 1024 * 1024;
const MATCHES: usize = 200;
const BOM: &[u8] = b"\xef\xbb\xbf";

pub(in crate::code) fn check_path(path: &str) -> Reply<()> {
    if path.len() > 4096
        || path.contains(['\\', ':', '\0'])
        || path.split('/').any(|name| {
            name.is_empty()
                || matches!(name, "." | "..")
                || name.eq_ignore_ascii_case(".git")
                || cfg!(windows) && name.ends_with(['.', ' '])
        })
    {
        return Err("invalid");
    }
    Ok(())
}

fn file_error(error: io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::NotFound => "missing",
        _ => "failed",
    }
}

pub(super) struct Snapshot {
    pub(super) bytes: Vec<u8>,
    handle: Handle,
    permissions: std::fs::Permissions,
}

fn encoded(text: &str, bom: bool, crlf: bool) -> Reply<Vec<u8>> {
    if text.len() > EDIT_BYTES {
        return Err("tooLarge");
    }
    if text.contains('\0') {
        return Err("invalid");
    }
    let mut bytes = Vec::new();
    if bom {
        bytes.extend_from_slice(BOM);
    }
    let text = text.replace("\r\n", "\n");
    if text.contains('\r') {
        return Err("invalid");
    }
    if crlf {
        bytes.extend_from_slice(text.replace('\n', "\r\n").as_bytes());
    } else {
        bytes.extend_from_slice(text.as_bytes());
    }
    if bytes.len() > EDIT_BYTES {
        return Err("tooLarge");
    }
    Ok(bytes)
}

pub(super) fn source(bytes: &[u8]) -> Reply<&str> {
    if bytes.contains(&0) {
        return Err("binary");
    }
    std::str::from_utf8(bytes.trim_prefix(BOM)).map_err(|_| "binary")
}

fn editable(bytes: &[u8]) -> bool {
    if bytes.len() > EDIT_BYTES {
        return false;
    }
    // Never silently normalize a file containing a mixture of line endings.
    !bytes.contains(&b'\r')
        || bytes.iter().enumerate().all(|(i, b)| match *b {
            b'\r' => bytes.get(i + 1) == Some(&b'\n'),
            b'\n' => i > 0 && bytes[i - 1] == b'\r',
            _ => true,
        })
}

#[derive(Serialize)]
struct Entry {
    path: String,
    directory: bool,
}

impl Folder {
    // Bind write preconditions to this checkout as well as file contents. A
    // reconnect can move to another clone with the same HEAD and staged tree.
    pub(super) fn checkout(&self) -> DefaultHasher {
        let mut stamp = DefaultHasher::new();
        self.root.hash(&mut stamp);
        self.directory.hash(&mut stamp);
        stamp
    }

    fn directory_at(&self, path: &str) -> Reply<File> {
        let mut dir = self.directory.as_file().try_clone().map_err(file_error)?;
        if !path.is_empty() {
            check_path(path)?;
            for name in path.split('/') {
                dir = fs::open_dir_beneath(&dir, name).map_err(file_error)?;
            }
        }
        Ok(dir)
    }

    pub(in crate::code) fn open(&self, path: &str) -> Reply<Handle> {
        check_path(path)?;
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let dir = self.directory_at(parent)?;
        let file = fs::open_file_beneath(&dir, name).map_err(file_error)?;
        Handle::from_file(file).map_err(file_error)
    }

    pub(super) fn snapshot(&self, path: &str) -> Reply<Snapshot> {
        let handle = self.open(path)?;
        let file = handle.as_file();
        let metadata = file.metadata().map_err(file_error)?;
        let size = metadata.len();
        if size > FILE_BYTES as u64 {
            return Err("tooLarge");
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(file_error)?;
        if bytes.len() as u64 != size
            || file.metadata().map_err(file_error)?.modified().ok() != metadata.modified().ok()
        {
            return Err("changed");
        }
        Ok(Snapshot {
            bytes,
            handle,
            permissions: metadata.permissions(),
        })
    }

    // Saving and reading compare only checkout, path and original bytes.
    // Replacing a file with the same contents leaves its version unchanged.
    pub(super) fn version(&self, path: &str, bytes: &[u8]) -> String {
        let mut stamp = self.checkout();
        path.hash(&mut stamp);
        format!("{:016x}{}", stamp.finish(), sha256_hex(bytes))
    }

    pub(super) fn working_version(&self, path: &str) -> Reply<String> {
        let snapshot = match self.snapshot(path) {
            Ok(snapshot) => snapshot,
            Err("missing") => return Ok("deleted".into()),
            Err(code) => return Err(code),
        };
        let mut version = self.version(path, &snapshot.bytes);
        // Git can stage a mode change without changing the contents.
        // Retain the identity of the specific file that was reviewed.
        let mut identity = DefaultHasher::new();
        snapshot.handle.hash(&mut identity);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            snapshot.permissions.mode().hash(&mut identity);
        }
        version.push_str(&format!("{:016x}", identity.finish()));
        Ok(version)
    }

    // The viewer already has this text. Reconstruct it beside the language
    // server instead of sending a whole file over the session link per jump.
    pub(in crate::code) fn document(&self, path: &str, version: &str) -> Reply<String> {
        let snapshot = self.snapshot(path)?;
        if self.version(path, &snapshot.bytes) != version {
            return Err("changed");
        }
        Ok(source(&snapshot.bytes)?.replace("\r\n", "\n"))
    }

    /// Multi-location answers can show excerpts from up to sixteen files.
    /// Limit each read to the first 128 KiB and omit a partial last line.
    pub(in crate::code) fn prefix(&self, path: &str) -> Reply<String> {
        const LIMIT: usize = 128 * 1024;
        let mut bytes = Vec::new();
        self.open(path)?
            .as_file()
            .take(LIMIT as u64)
            .read_to_end(&mut bytes)
            .map_err(file_error)?;
        if bytes.len() == LIMIT {
            bytes.truncate(bytes.iter().rposition(|b| *b == b'\n').unwrap_or(0));
        }
        Ok(source(&bytes)?.to_owned())
    }

    pub(super) fn read(&self, path: &str, known: Option<&str>) -> Reply {
        let snapshot = self.snapshot(path)?;
        let version = self.version(path, &snapshot.bytes);
        // The version is of the bytes alone. The same bytes can become
        // writable, or stop being so.
        let can_edit = editable(&snapshot.bytes) && fs::can_write(&self.root.join(path));
        if known == Some(version.as_str()) {
            return Ok(json!({"unchanged":true, "version": version, "editable": can_edit}));
        }
        let text = source(&snapshot.bytes)?.replace("\r\n", "\n");
        Ok(json!({"text": text, "version": version, "editable": can_edit}))
    }

    pub(super) fn save(&self, path: &str, expected: &str, text: &str) -> Reply {
        let original = self.snapshot(path)?;
        if expected != self.version(path, &original.bytes) {
            return Err("changed");
        }
        source(&original.bytes)?;
        let target = self.root.join(path);
        if !editable(&original.bytes) || !fs::can_write(&target) {
            return Err("invalid");
        }
        let bytes = encoded(
            text,
            original.bytes.starts_with(BOM),
            original.bytes.contains(&b'\r'),
        )?;
        let mut tmp = tempfile::NamedTempFile::new_in(target.parent().ok_or("invalid")?)
            .map_err(file_error)?;
        tmp.write_all(&bytes).map_err(file_error)?;
        tmp.as_file()
            .set_permissions(original.permissions.clone())
            .map_err(file_error)?;
        tmp.as_file().sync_data().map_err(file_error)?;

        // Leave the agent free to write while staging the replacement. Check
        // the bytes and mode again, then verify the name still points to the
        // same file in the same checkout immediately before the rename.
        let current = self.snapshot(path)?;
        self.check()?;
        if current.handle != original.handle
            || current.permissions != original.permissions
            || current.bytes != original.bytes
            || self.open(path)? != original.handle
        {
            return Err("changed");
        }
        tmp.persist(&target)
            .map_err(|error| file_error(error.error))?;
        Ok(json!({"version": self.version(path, &bytes)}))
    }

    fn children(&self, path: &str, remaining: &mut usize) -> Reply<Vec<Entry>> {
        let dir = self.directory_at(path)?;
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(self.root.join(path)).map_err(file_error)? {
            if *remaining == 0 {
                break;
            }
            *remaining -= 1;
            let entry = entry.map_err(file_error)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let kind = entry.file_type().map_err(file_error)?;
            let full = if path.is_empty() {
                name
            } else {
                format!("{path}/{name}")
            };
            if check_path(&full).is_ok() && (kind.is_dir() || kind.is_file()) {
                entries.push(Entry {
                    path: full,
                    directory: kind.is_dir(),
                });
            }
        }
        if Handle::from_file(dir).map_err(file_error)?
            != Handle::from_path(self.root.join(path)).map_err(file_error)?
        {
            return Err("changed");
        }
        Ok(entries)
    }

    /// A folder with more entries than the list shows gives its first ones in
    /// order, not the ones the disk happened to return first.
    pub(super) fn list(&self, path: &str) -> Reply {
        let mut remaining = DIRECTORY_READ;
        let mut entries = self.children(path, &mut remaining)?;
        entries.sort_by(|a, b| {
            b.directory
                .cmp(&a.directory)
                .then_with(|| a.path.cmp(&b.path))
        });
        let truncated = remaining == 0 || entries.len() > DIRECTORY_ENTRIES;
        entries.truncate(DIRECTORY_ENTRIES);
        Ok(json!({"entries": entries, "truncated": truncated}))
    }

    pub(super) async fn search(&self, query: &str) -> Reply {
        if query.len() > 256 {
            return Err("invalid");
        }
        let needle = query.to_lowercase();
        // A better match can appear after the first page, including in an
        // unsorted directory. Retain only the best page while scanning.
        let mut paths = BTreeSet::new();
        let mut overflow = false;
        // A checkout can have a million names and a query runs on every
        // pause in typing: one buffer for all of them, and the path rule
        // only for the few that match.
        let mut plain = String::new();
        let mut consider = |path: &str| {
            let folded;
            let lower = if path.is_ascii() {
                plain.clear();
                plain.push_str(path);
                plain.make_ascii_lowercase();
                plain.as_str()
            } else {
                folded = path.to_lowercase();
                folded.as_str()
            };
            let name = lower.rsplit('/').next().unwrap_or_default();
            let rank = if name == needle || lower == needle {
                0
            } else if name.starts_with(&needle) {
                1
            } else if name.contains(&needle) {
                2
            } else if lower.contains(&needle) {
                3
            } else {
                return;
            };
            if check_path(path).is_err() {
                return;
            }
            paths.insert((rank, path.to_owned()));
            if paths.len() > MATCHES {
                paths.pop_last();
                overflow = true;
            }
        };
        let truncated = if self.is_git() {
            self.git_records(
                &[
                    "ls-files",
                    "-z",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                ],
                NAMES_BYTES,
                |record| {
                    if let Ok(name) = str::from_utf8(record) {
                        consider(name);
                    }
                },
            )
            .await?
        } else {
            let mut queue = vec![String::new()];
            let mut remaining = SEARCH_ENTRIES;
            while let Some(path) = queue.pop() {
                if remaining == 0 {
                    break;
                }
                let Ok(entries) = self.children(&path, &mut remaining) else {
                    continue;
                };
                for entry in entries {
                    if entry.directory {
                        queue.push(entry.path);
                    } else {
                        consider(&entry.path);
                    }
                }
            }
            remaining == 0
        };
        let paths: Vec<_> = paths.into_iter().map(|(_, path)| path).collect();
        Ok(json!({"paths": paths, "truncated": truncated || overflow}))
    }
}
