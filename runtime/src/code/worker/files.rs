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
const SEARCH_ENTRIES: usize = 20_000;
const MATCHES: usize = 200;
const BOM: &[u8] = b"\xef\xbb\xbf";

pub(super) fn check_path(path: &str) -> Reply<()> {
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
    pub(super) version: String,
}

fn binding(mut checkout: DefaultHasher, path: &str) -> String {
    path.hash(&mut checkout);
    format!("{:016x}", checkout.finish())
}

// The stable part identifies the contents the person saw. A separate identity
// guards Git staging and the final check immediately before atomic replacement.
fn version(checkout: DefaultHasher, file: &Handle, path: &str, bytes: &[u8]) -> String {
    let mut stamp = DefaultHasher::new();
    file.hash(&mut stamp);
    #[cfg(unix)]
    if let Ok(metadata) = file.as_file().metadata() {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode().hash(&mut stamp);
    }
    let format = u8::from(bytes.starts_with(BOM)) + 2 * u8::from(bytes.contains(&b'\r'));
    format!(
        "{}-{format}-{}.{:016x}",
        binding(checkout, path),
        sha256_hex(bytes),
        stamp.finish()
    )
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
            version: version(self.checkout(), &handle, path, &bytes),
            bytes,
        })
    }

    pub(super) fn read(&self, path: &str) -> Reply {
        let Snapshot { bytes, version } = self.snapshot(path)?;
        let text = source(&bytes)?.replace("\r\n", "\n");
        let can_edit = editable(&bytes) && fs::can_write(&self.root.join(path));
        Ok(json!({"text": text, "version": version, "editable": can_edit}))
    }

    pub(super) fn save(&self, path: &str, expected: &str, text: &str) -> Reply {
        let snapshot = self.snapshot(path)?;
        if expected.split_once('.').map(|v| v.0) != snapshot.version.split_once('.').map(|v| v.0) {
            return Err("changed");
        }
        source(&snapshot.bytes)?;
        let target = self.root.join(path);
        if !editable(&snapshot.bytes) || !fs::can_write(&target) {
            return Err("invalid");
        }
        let bytes = encoded(
            text,
            snapshot.bytes.starts_with(BOM),
            snapshot.bytes.contains(&b'\r'),
        )?;
        let parent = target.parent().ok_or("invalid")?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(file_error)?;
        tmp.write_all(&bytes).map_err(file_error)?;
        // Serialize competing saves of this version, including by another worker.
        // An external writer can ignore advisory locks, so check the bytes again.
        let original = self.open(path).map_err(|_| "changed")?;
        let file = original.as_file();
        file.try_lock().map_err(|_| "busy")?;
        let permissions = file.metadata().map_err(file_error)?.permissions();
        tmp.as_file()
            .set_permissions(permissions)
            .map_err(file_error)?;
        tmp.as_file().sync_data().map_err(file_error)?;
        let mut current = Vec::with_capacity(snapshot.bytes.len());
        file.take(EDIT_BYTES as u64 + 1)
            .read_to_end(&mut current)
            .map_err(file_error)?;
        self.check()?;
        if version(self.checkout(), &original, path, &current) != snapshot.version
            || self.open(path)? != original
        {
            return Err("changed");
        }
        let saved = tmp
            .persist(&target)
            .map_err(|error| file_error(error.error))?;
        let saved = Handle::from_file(saved).map_err(file_error)?;
        Ok(json!({"version": version(self.checkout(), &saved, path, &bytes)}))
    }

    // A vanished file requires an explicit user choice. Never replace a file
    // recreated by another writer between the prompt and the click.
    pub(super) fn recreate(&self, path: &str, expected: &str, text: &str) -> Reply {
        check_path(path)?;
        let mut fields = expected.split('-');
        if fields.next() != Some(binding(self.checkout(), path).as_str()) {
            return Err("changed");
        }
        let format = match fields.next() {
            Some("0") => 0,
            Some("1") => 1,
            Some("2") => 2,
            Some("3") => 3,
            _ => return Err("invalid"),
        };
        let bytes = encoded(text, format & 1 != 0, format & 2 != 0)?;
        let parent = path.rsplit_once('/').map_or("", |p| p.0);
        let dir = Handle::from_file(self.directory_at(parent)?).map_err(file_error)?;
        let directory = self.root.join(parent);
        let mut tmp = tempfile::NamedTempFile::new_in(&directory).map_err(file_error)?;
        tmp.write_all(&bytes).map_err(file_error)?;
        tmp.as_file().sync_data().map_err(file_error)?;
        self.check()?;
        if Handle::from_file(self.directory_at(parent)?).map_err(file_error)? != dir {
            return Err("changed");
        }
        let saved = tmp
            .persist_noclobber(self.root.join(path))
            .map_err(|error| {
                if error.error.kind() == io::ErrorKind::AlreadyExists {
                    "changed"
                } else {
                    file_error(error.error)
                }
            })?;
        let saved = Handle::from_file(saved).map_err(file_error)?;
        Ok(json!({"version":version(self.checkout(),&saved,path,&bytes)}))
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

    pub(super) fn list(&self, path: &str) -> Reply {
        let mut remaining = DIRECTORY_ENTRIES + 1;
        let mut entries = self.children(path, &mut remaining)?;
        entries.truncate(DIRECTORY_ENTRIES);
        entries.sort_by(|a, b| {
            b.directory
                .cmp(&a.directory)
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok(json!({"entries": entries, "truncated": remaining == 0}))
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
        let mut consider = |path: &str| {
            let lower = path.to_lowercase();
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
            paths.insert((rank, path.to_owned()));
            if paths.len() > MATCHES {
                paths.pop_last();
                overflow = true;
            }
        };
        let truncated = if self.is_git() {
            let names = self
                .git(
                    &[
                        "ls-files",
                        "-z",
                        "--cached",
                        "--others",
                        "--exclude-standard",
                    ],
                    FILE_BYTES,
                )
                .await?;
            for record in names.split_inclusive(|&b| b == 0) {
                if let Some(name) = record
                    .strip_suffix(&[0])
                    .and_then(|s| str::from_utf8(s).ok())
                    && check_path(name).is_ok()
                {
                    consider(name);
                }
            }
            names.len() > FILE_BYTES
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
