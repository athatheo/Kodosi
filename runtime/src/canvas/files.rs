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
static TEMP: LazyLock<PathBuf> = LazyLock::new(|| {
    let folder = std::env::temp_dir();
    kodosi_os::fs::canonicalize(&folder).unwrap_or(folder)
});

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
    recovered: bool,
}

impl From<std::fs::Metadata> for Seen {
    fn from(metadata: std::fs::Metadata) -> Self {
        Self {
            bytes: metadata.len(),
            modified: metadata.modified().ok(),
            recovered: false,
        }
    }
}

struct Item {
    path: PathBuf,
    copy: Option<PathBuf>,
    saved_digest: Option<String>,
    listed: CanvasItem,
    seen: Option<Seen>,
    digest: Option<String>,
}

impl Item {
    fn recovered(&self) -> bool {
        self.seen.as_ref().is_some_and(|seen| seen.recovered)
    }

    fn source(&self) -> &Path {
        self.copy
            .as_deref()
            .filter(|_| self.recovered())
            .unwrap_or(&self.path)
    }

    async fn update(&mut self, seen: Seen, view: Option<DocumentView>) {
        self.listed.view = view;
        self.listed.bytes = seen.bytes;
        self.listed.missing = false;
        self.seen = Some(seen);
        self.listed.recovered_path = self.recovered().then(|| key_of(self.source()));
        if self.copy.is_some()
            && !self.recovered()
            && let Ok((_, digest, _, _)) = self.load().await
        {
            self.digest.get_or_insert(digest);
        }
    }

    async fn inspect(&self) -> Option<Seen> {
        match tokio::fs::metadata(&self.path).await {
            Ok(metadata) => metadata.is_file().then(|| metadata.into()),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && (self.seen.is_none() || self.recovered()) =>
            {
                let metadata = tokio::fs::symlink_metadata(self.copy.as_ref()?)
                    .await
                    .ok()?;
                (metadata.is_file() && metadata.len() <= MOST_FILE_BYTES).then(|| Seen {
                    recovered: true,
                    ..metadata.into()
                })
            }
            Err(_) => None,
        }
    }

    async fn save(path: PathBuf, bytes: Bytes) -> bool {
        let saved = tokio::task::spawn_blocking(move || {
            let existing = std::fs::symlink_metadata(&path)
                .is_ok_and(|meta| meta.is_file() && meta.len() <= MOST_FILE_BYTES);
            if existing
                && let Some(previous) = kodosi_os::fs::read_private(&path)?
                && previous.as_slice() == bytes.as_ref()
            {
                return Ok(());
            }
            kodosi_os::fs::write_private(&path, &bytes).inspect_err(|_| {
                if existing {
                    drop(std::fs::remove_file(path));
                }
            })
        })
        .await
        .map_err(std::io::Error::other)
        .flatten();
        if let Err(error) = saved {
            tracing::warn!(%error, "could not keep a temporary canvas page");
            return false;
        }
        true
    }

    async fn load(&mut self) -> Result<(Bytes, String, Seen, Option<DocumentView>), Text> {
        let (bytes, digest, mut seen, view) =
            load(self.source().to_owned(), self.listed.name.clone()).await?;
        seen.recovered = self.recovered();
        if !seen.recovered
            && let Some(copy) = &self.copy
            && self.saved_digest.as_ref() != Some(&digest)
        {
            self.saved_digest = Self::save(copy.clone(), bytes.clone())
                .await
                .then(|| digest.clone());
        }
        Ok((bytes, digest, seen, view))
    }

    async fn forget(&self) {
        if let Some(copy) = &self.copy {
            drop(tokio::fs::remove_file(copy).await);
        }
    }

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

pub(super) struct Files {
    pages: PathBuf,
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
    pub(super) fn new(folder: &Path) -> Self {
        Self {
            pages: folder.to_owned(),
            items: Vec::new(),
            snapshot: None,
        }
    }

    async fn item(&self, path: PathBuf, key: String, kind: CanvasKind, changed: u64) -> Item {
        let copy = if is_html(&path) {
            let copy = self
                .pages
                .join(crate::hex::sha256_hex(key.as_bytes()))
                .with_extension("html");
            let temporary = path.starts_with(&*TEMP)
                || cfg!(unix) && path.starts_with("/tmp")
                || cfg!(target_os = "macos") && path.starts_with("/private/tmp");
            (temporary || tokio::fs::try_exists(&copy).await.unwrap_or(false)).then_some(copy)
        } else {
            None
        };
        Item {
            listed: CanvasItem {
                key,
                recovered_path: None,
                name: name_of(&path),
                kind,
                view: None,
                revision: changed,
                bytes: 0,
                changed,
                missing: false,
            },
            path,
            copy,
            saved_digest: None,
            seen: None,
            digest: None,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(super) fn contains(&self, key: &str) -> bool {
        self.items.iter().any(|item| item.listed.key == key)
    }

    pub(super) fn items(&self) -> Vec<CanvasItem> {
        self.items.iter().map(|item| item.listed.clone()).collect()
    }

    pub(super) fn file(&self, key: &str) -> Option<(PathBuf, String)> {
        let item = self.items.iter().find(|item| item.listed.key == key)?;
        Some((item.source().to_owned(), item.listed.name.clone()))
    }

    pub(super) fn saved(&self) -> (Vec<String>, Option<usize>) {
        let paths = self
            .items
            .iter()
            .map(|item| item.listed.key.clone())
            .collect();
        let preferred = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.listed.missing)
            .max_by_key(|(_, item)| item.listed.changed)
            .map(|(index, _)| index);
        (paths, preferred)
    }

    pub(super) async fn show(&mut self, files: Vec<Examined>, stamp: &Stamp) -> Showing {
        let mut shown = Vec::new();
        for Examined {
            path,
            kind,
            view,
            mut seen,
            loads,
        } in files
        {
            let key = key_of(&path);
            let changed = stamp.next();
            let mut item = match self
                .items
                .iter()
                .position(|item| item.listed.key == key || item.source() == path)
            {
                Some(at) => {
                    let mut item = self.items.remove(at);
                    seen.recovered = item.path != path;
                    if item.changed(&seen) {
                        item.revise(changed);
                    }
                    item
                }
                None => self.item(path, key, kind, changed).await,
            };
            item.listed.changed = changed;
            item.update(seen, view).await;
            shown.push(Shown {
                key: item.listed.key.clone(),
                name: item.listed.name.clone(),
                loads,
            });
            self.items.insert(0, item);
        }
        let mut dropped = Vec::new();
        for item in self.items.drain(MOST_ITEMS.min(self.items.len())..) {
            item.forget().await;
            dropped.push(item.listed.name);
        }
        if shown.len() > 1
            && let Some(item) = self
                .items
                .iter_mut()
                .find(|item| item.listed.key == shown[0].key)
        {
            item.listed.changed = stamp.next();
        }
        self.forget_unlisted_snapshot();
        Showing { shown, dropped }
    }

    pub(super) async fn restore(
        &mut self,
        paths: Vec<String>,
        preferred: Option<usize>,
        stamp: &Stamp,
    ) {
        for key in paths.into_iter().take(MOST_ITEMS).rev() {
            let path = PathBuf::from(&key);
            let Some(kind) = kind_of(&path) else { continue };
            if !self.contains(&key) {
                let item = self.item(path, key, kind, stamp.next()).await;
                self.items.insert(0, item);
            }
        }
        self.check(stamp).await;
        self.prune().await;
        if let Some(index) = preferred
            && let Some(item) = self.items.get_mut(index)
            && !item.listed.missing
        {
            item.listed.changed = stamp.next();
        }
    }

    async fn prune(&self) {
        let Ok(mut entries) = tokio::fs::read_dir(&self.pages).await else {
            return;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".html"))
                .and_then(crate::hex::hash_from_hex)
                .is_some()
                && !self
                    .items
                    .iter()
                    .any(|item| item.copy.as_ref() == Some(&path))
            {
                drop(tokio::fs::remove_file(path).await);
            }
        }
    }

    pub(super) async fn check(&mut self, stamp: &Stamp) -> Checked {
        let mut any = false;
        let mut changed = Vec::new();
        for item in &mut self.items {
            match item.inspect().await {
                None if !item.listed.missing => {
                    item.listed.missing = true;
                    item.listed.changed = if item.seen.is_some() { stamp.next() } else { 0 };
                    any = true;
                }
                Some(seen) if item.changed(&seen) => {
                    if item.seen.is_some() || item.listed.missing {
                        item.revise(stamp.next());
                        changed.push(item.listed.key.clone());
                    }
                    let view = view_of(&item.path, seen.bytes).await;
                    item.update(seen, view).await;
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

    pub(super) async fn remove(&mut self, keys: &[String]) {
        for item in self.items.extract_if(.., |item| {
            keys.is_empty() || keys.contains(&item.listed.key)
        }) {
            item.forget().await;
        }
        self.forget_unlisted_snapshot();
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
            let (bytes, digest, seen, view) = item.load().await?;
            if item
                .digest
                .as_ref()
                .is_some_and(|previous| previous != &digest)
            {
                item.revise(stamp.next());
                item.listed.bytes = seen.bytes;
                item.listed.view = view;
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
            data: super::BASE64.encode(&snapshot.bytes[start..end]),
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

async fn load(
    path: PathBuf,
    name: String,
) -> Result<(Bytes, String, Seen, Option<DocumentView>), Text> {
    tokio::task::spawn_blocking(move || {
        let most = if page_source(&path) {
            MOST_PAGE_SOURCE
        } else {
            MOST_FILE_BYTES
        };
        let file = std::fs::File::open(&path)
            .map_err(|_| text!("{name} could not be read.", name = &name))?;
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
        let view = super::view_of(&path).filter(|view| {
            *view != DocumentView::Text
                || (source.len() as u64 <= MOST_PAGE_SOURCE && FORMATS.opens(&path, &source))
        });
        let bytes = if page_source(&path) {
            page::page(&name, &source)
        } else {
            source
        };
        let digest = crate::hex::sha256_hex(&bytes);
        Ok((Bytes::from(bytes), digest, seen.into(), view))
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
