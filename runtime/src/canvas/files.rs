use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

use base64::Engine as _;
use bytes::Bytes;

use super::{
    CanvasAnswer, CanvasItem, CanvasKind, DocumentView, MOST_FILE_BYTES, MOST_ITEMS, MOST_KEY,
    PART_BYTES, kind_of, page,
};
use crate::text::Text;

pub(crate) const MOST_PAGE_SOURCE: u64 = 8 * 1024 * 1024;
const NAME_CHARACTERS: usize = 128;
const SNAPSHOT_KEPT: std::time::Duration = std::time::Duration::from_mins(1);

static FORMATS: LazyLock<documents::Formats> = LazyLock::new(documents_cli::formats);

#[derive(Clone, Default)]
pub(super) struct Stamp(Arc<AtomicU64>);

impl Stamp {
    pub(super) fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(super) fn now(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    bytes: u64,
    modified: Option<SystemTime>,
}

impl From<std::fs::Metadata> for Seen {
    fn from(metadata: std::fs::Metadata) -> Self {
        Self {
            bytes: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

struct Item {
    path: PathBuf,
    listed: CanvasItem,
    seen: Option<Seen>,
    digest: Option<String>,
}

impl Item {
    fn changed(&self, seen: &Seen) -> bool {
        self.listed.missing || self.seen.as_ref() != Some(seen)
    }

    fn revise(&mut self, revision: u64) {
        self.listed.revision = revision;
        self.listed.changed = revision;
        self.digest = None;
    }
}

pub(super) struct Checked {
    pub(super) any: bool,
    pub(super) changed: Vec<String>,
}

pub(super) struct Examined {
    path: PathBuf,
    kind: CanvasKind,
    view: Option<DocumentView>,
    seen: Seen,
    pub loads: Option<String>,
}

impl Examined {
    pub(super) fn name(&self) -> String {
        name_of(&self.path)
    }

    pub(super) fn address(&self) -> Option<String> {
        reqwest::Url::from_file_path(&self.path)
            .ok()
            .map(String::from)
    }
}

struct Snapshot {
    key: String,
    revision: u64,
    bytes: Bytes,
    used: tokio::time::Instant,
}

pub(super) struct Shown {
    pub key: String,
    pub name: String,
    pub loads: Option<String>,
}

pub(super) struct Showing {
    pub shown: Vec<Shown>,
    pub dropped: Vec<String>,
}

#[derive(Default)]
pub(super) struct Files {
    items: Vec<Item>,
    snapshot: Option<Snapshot>,
}

pub(super) async fn examine_all(paths: Vec<PathBuf>) -> Result<Vec<Examined>, Text> {
    let mut checked = Vec::with_capacity(paths.len());
    for path in paths {
        checked.push(examine(path).await?);
    }
    Ok(checked)
}

impl Files {
    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(super) fn contains(&self, key: &str) -> bool {
        self.items.iter().any(|item| item.listed.key == key)
    }

    pub(super) fn items(&self) -> Vec<CanvasItem> {
        self.items.iter().map(|item| item.listed.clone()).collect()
    }

    pub(super) fn take(&mut self, key: &str) -> Option<(PathBuf, String)> {
        let at = self.items.iter().position(|item| item.listed.key == key)?;
        let item = self.items.remove(at);
        self.forget_unlisted_snapshot();
        Some((item.path, item.listed.name))
    }

    pub(super) fn show(&mut self, files: Vec<Examined>, stamp: &Stamp) -> Showing {
        let mut shown = Vec::new();
        for Examined {
            path,
            kind,
            view,
            seen,
            loads,
        } in files
        {
            let key = key_of(&path);
            let name = name_of(&path);
            let changed = stamp.next();
            let item = match self.items.iter().position(|item| item.listed.key == key) {
                Some(at) => {
                    let mut item = self.items.remove(at);
                    if item.changed(&seen) {
                        item.revise(changed);
                    }
                    item.listed.view = view;
                    item.listed.bytes = seen.bytes;
                    item.listed.missing = false;
                    item.listed.changed = changed;
                    item.seen = Some(seen);
                    item
                }
                None => Item {
                    listed: CanvasItem {
                        key,
                        name: name.clone(),
                        kind,
                        view,
                        revision: changed,
                        bytes: seen.bytes,
                        changed,
                        missing: false,
                    },
                    path,
                    seen: Some(seen),
                    digest: None,
                },
            };
            shown.push(Shown {
                key: item.listed.key.clone(),
                name,
                loads,
            });
            self.items.insert(0, item);
        }
        let dropped = self
            .items
            .drain(MOST_ITEMS.min(self.items.len())..)
            .map(|item| item.listed.name)
            .collect();
        self.forget_unlisted_snapshot();
        Showing { shown, dropped }
    }

    pub(super) fn restore(&mut self, paths: Vec<PathBuf>, stamp: &Stamp) {
        for path in paths.into_iter().take(MOST_ITEMS) {
            let Some(kind) = kind_of(&path) else { continue };
            let key = key_of(&path);
            if self.items.iter().any(|item| item.listed.key == key) {
                continue;
            }
            let changed = stamp.next();
            self.items.push(Item {
                listed: CanvasItem {
                    key,
                    name: name_of(&path),
                    kind,
                    view: super::view_of(&path),
                    revision: changed,
                    bytes: 0,
                    changed,
                    missing: false,
                },
                path,
                seen: None,
                digest: None,
            });
        }
    }

    pub(super) async fn check(&mut self, stamp: &Stamp) -> Checked {
        let mut any = false;
        let mut changed = Vec::new();
        for item in &mut self.items {
            let seen = tokio::fs::metadata(&item.path)
                .await
                .ok()
                .filter(std::fs::Metadata::is_file)
                .map(Seen::from);
            match seen {
                None if !item.listed.missing => {
                    item.listed.missing = true;
                    item.listed.changed = stamp.next();
                    any = true;
                }
                Some(seen) if item.changed(&seen) => {
                    if item.seen.is_some() || item.listed.missing {
                        item.revise(stamp.next());
                        changed.push(item.listed.key.clone());
                    }
                    item.listed.view = view_of(&item.path, seen.bytes).await;
                    item.listed.bytes = seen.bytes;
                    item.listed.missing = false;
                    item.seen = Some(seen);
                    any = true;
                }
                _ => {}
            }
        }
        if self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.used.elapsed() > SNAPSHOT_KEPT)
        {
            self.snapshot = None;
        }
        Checked { any, changed }
    }

    pub(super) fn remove(&mut self, keys: &[String]) -> usize {
        let before = self.items.len();
        self.items
            .retain(|item| !keys.is_empty() && !keys.contains(&item.listed.key));
        self.forget_unlisted_snapshot();
        before - self.items.len()
    }

    fn forget_unlisted_snapshot(&mut self) {
        self.snapshot = self
            .snapshot
            .take()
            .filter(|snapshot| self.contains(&snapshot.key));
    }

    pub(super) async fn read(
        &mut self,
        key: &str,
        revision: u64,
        offset: u64,
        stamp: &Stamp,
    ) -> Result<CanvasAnswer, Text> {
        let item = self
            .items
            .iter_mut()
            .find(|item| item.listed.key == key)
            .ok_or_else(|| text!("This item is no longer on the canvas."))?;
        if item.listed.missing {
            return Err(text!(
                "{name} is missing. The agent can show it again.",
                name = &item.listed.name
            ));
        }
        let fresh = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.key == key && snapshot.revision == revision);
        if item.listed.revision == revision && !fresh {
            let (bytes, digest, seen) = load(item.path.clone(), item.listed.name.clone()).await?;
            // Another reader can evict our snapshot before the metadata poll sees an edit.
            if item
                .digest
                .as_ref()
                .is_some_and(|previous| previous != &digest)
            {
                item.revise(stamp.next());
                item.listed.bytes = seen.bytes;
                item.listed.view = super::view_of(&item.path).filter(|view| {
                    *view != DocumentView::Text
                        || (seen.bytes <= MOST_PAGE_SOURCE && FORMATS.opens(&item.path, &bytes))
                });
                item.seen = Some(seen);
            }
            item.digest = Some(digest);
            self.snapshot = Some(Snapshot {
                key: key.to_owned(),
                revision: item.listed.revision,
                bytes,
                used: tokio::time::Instant::now(),
            });
        }
        if item.listed.revision != revision {
            return Ok(CanvasAnswer::Stale {
                key: key.to_owned(),
                revision: item.listed.revision,
            });
        }
        let snapshot = self
            .snapshot
            .as_mut()
            .ok_or_else(|| text!("The canvas could not read the file."))?;
        snapshot.used = tokio::time::Instant::now();
        let total = snapshot.bytes.len();
        let start =
            usize::try_from(offset).map_err(|_| Text::plain("This part is past the end."))?;
        if start > total || (start == total && total > 0) {
            return Err(Text::plain("This part is past the end."));
        }
        let end = (start + PART_BYTES).min(total);
        Ok(CanvasAnswer::Part {
            key: key.to_owned(),
            name: item.listed.name.clone(),
            kind: item.listed.kind,
            revision,
            offset,
            total: total as u64,
            data: base64::engine::general_purpose::STANDARD.encode(&snapshot.bytes[start..end]),
        })
    }
}

async fn examine(path: PathBuf) -> Result<Examined, Text> {
    let shown = path.display().to_string();
    let kind = kind_of(&path).ok_or_else(|| {
        Text::plain(format!(
            "{shown}: the canvas shows pages (HTML, Markdown, text), pictures, documents, sheets, presentations and PDFs."
        ))
    })?;
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|_| Text::plain(format!("There is no file {shown}.")))?;
    if !metadata.is_file() {
        return Err(Text::plain(format!("{shown} is not a file.")));
    }
    let most = if page_source(&path) {
        MOST_PAGE_SOURCE
    } else {
        MOST_FILE_BYTES
    };
    if metadata.len() > most {
        return Err(Text::plain(format!(
            "{shown} has {} MB. The canvas takes files up to {} MB.",
            metadata.len().div_ceil(1024 * 1024),
            most / 1024 / 1024
        )));
    }
    let path = kodosi_os::fs::canonicalize(&path).unwrap_or(path);
    if key_of(&path).len() > MOST_KEY {
        return Err(Text::plain(format!(
            "The path of {shown} is too long for the canvas."
        )));
    }
    let loads = if is_html(&path) {
        tokio::fs::read(&path)
            .await
            .ok()
            .and_then(|source| page::network_reference(&source))
    } else {
        None
    };
    Ok(Examined {
        view: view_of(&path, metadata.len()).await,
        path,
        kind,
        seen: metadata.into(),
        loads,
    })
}

async fn view_of(path: &Path, bytes: u64) -> Option<DocumentView> {
    let view = super::view_of(path)?;
    if view != DocumentView::Text {
        return Some(view);
    }
    if bytes > MOST_PAGE_SOURCE {
        return None;
    }
    let file = tokio::fs::read(path).await.ok()?;
    FORMATS.opens(path, &file).then_some(view)
}

async fn load(path: PathBuf, name: String) -> Result<(Bytes, String, Seen), Text> {
    tokio::task::spawn_blocking(move || {
        let most = if page_source(&path) {
            MOST_PAGE_SOURCE
        } else {
            MOST_FILE_BYTES
        };
        let file = std::fs::File::open(&path)
            .map_err(|_| text!("{name} could not be read.", name = &name))?;
        // Sample the open handle before reading. A new file installed at
        // the same path during this read still needs the next metadata poll.
        let seen = file
            .metadata()
            .map_err(|_| text!("{name} could not be read.", name = &name))?;
        let mut source = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(file, most + 1), &mut source)
            .map_err(|_| text!("{name} could not be read.", name = &name))?;
        if source.len() as u64 > most {
            return Err(text!(
                "{name} grew past {most} MB.",
                name = &name,
                most = most / 1024 / 1024
            ));
        }
        let bytes = if page_source(&path) {
            page::page(&name, &source)
        } else {
            source
        };
        let digest = crate::hex::sha256_hex(&bytes);
        Ok((Bytes::from(bytes), digest, seen.into()))
    })
    .await
    .map_err(|_| text!("The canvas could not read the file."))?
}

fn page_source(path: &Path) -> bool {
    kind_of(path) == Some(CanvasKind::Page) && !is_html(path)
}

fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "html" | "htm"))
}

pub(super) fn key_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| key_of(path), |name| name.to_string_lossy().into_owned())
        .chars()
        .take(NAME_CHARACTERS)
        .collect()
}
