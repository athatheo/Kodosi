mod chromium;
mod firefox;
mod safari;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags, config::DbConfig};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Error, devtools::Devtools};

const COPIED_FILE: &str = "copied-sign-ins.json";
const COOKIES_PER_CALL: usize = 500;
const GONE: f64 = 1.0;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Chromium(&'static chromium::Family),
    Firefox,
    Safari,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInSource {
    pub name: String,
    pub browser: &'static str,
    pub protected: bool,
    kind: Kind,
    folder: PathBuf,
}

#[derive(Debug)]
pub struct SignIns {
    cookies: Vec<Cookie>,
}

impl SignIns {
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }
}

// A leading dot records a domain cookie. Do not widen a selection to a parent or sibling site.
fn selected(site: Option<&str>, domain: &str) -> bool {
    site.is_none_or(|host| {
        domain
            .strip_prefix('.')
            .unwrap_or(domain)
            .eq_ignore_ascii_case(host)
    })
}

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    #[error("{0} did not give Kodosi the key of its sign-ins.")]
    NoAccess(String),
    #[error("{0} keeps its sign-ins locked on this computer.")]
    Locked(String),
    #[error("macOS lets only apps with Full Disk Access read the sign-ins of {0}.")]
    Protected(String),
    #[error("The sign-ins could not be read: {0}")]
    Store(String),
    #[error("The browser did not confirm the copy.")]
    Unconfirmed,
    #[error(transparent)]
    Browser(#[from] Error),
}

impl From<rusqlite::Error> for CopyError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error.to_string())
    }
}

impl From<io::Error> for CopyError {
    fn from(error: io::Error) -> Self {
        #[cfg(target_os = "macos")]
        if error.raw_os_error() == Some(rustix::io::Errno::PERM.raw_os_error()) {
            return Self::Protected(String::new());
        }
        Self::Store(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Cookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    secure: bool,
    http_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    same_site: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires: Option<f64>,
}

pub(super) const fn same_site_of(value: i64) -> Option<&'static str> {
    match value {
        0 => Some("None"),
        1 => Some("Lax"),
        2 => Some("Strict"),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Key {
    domain: String,
    name: String,
    path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pending: bool,
}

impl SignInSource {
    fn protected(name: &str, browser: &'static str, kind: Kind, folder: PathBuf) -> Self {
        Self {
            name: name.to_owned(),
            browser,
            protected: true,
            kind,
            folder,
        }
    }

    pub async fn read(&self, working: &Path, site: Option<String>) -> Result<SignIns, CopyError> {
        let source = self.clone();
        let working = working.to_owned();
        tokio::task::spawn_blocking(move || {
            let cookies = read_source(&source, &working, site.as_deref());
            drop(std::fs::remove_dir_all(working));
            Ok(SignIns { cookies: cookies? })
        })
        .await
        .map_err(|error| CopyError::Store(error.to_string()))?
    }
}

fn sites<'a>(domains: impl Iterator<Item = &'a str>) -> usize {
    domains
        .map(|domain| domain.trim_start_matches('.'))
        .collect::<BTreeSet<_>>()
        .len()
}

pub fn copied_sites(profiles: &Path, profile: &str) -> Result<usize, CopyError> {
    let keys = read_keys(&profiles.join(profile))?;
    Ok(sites(keys.iter().map(|key| key.domain.as_str())))
}

pub fn sign_in_sources() -> Vec<SignInSource> {
    let Some(home) = std::env::home_dir().filter(|home| !home.is_empty()) else {
        return Vec::new();
    };
    let mut sources = chromium::sources(&home);
    sources.extend(firefox::sources(&home));
    sources.extend(safari::sources(&home));
    sources
}

#[cfg(target_os = "macos")]
fn readable(path: &Path) -> bool {
    rustix::fs::access(path, rustix::fs::Access::READ_OK).is_ok()
}

#[cfg(not(target_os = "macos"))]
fn readable(_path: &Path) -> bool {
    true
}

fn store_copy(store: &Path, working: &Path) -> Result<PathBuf, CopyError> {
    std::fs::create_dir_all(working)?;
    let copy = working.join("store");
    copy_data(store, &copy)?;
    for ending in ["-wal", "-shm", "-journal"] {
        let mut name = store.as_os_str().to_owned();
        name.push(ending);
        let beside = PathBuf::from(name);
        if beside.exists() {
            let mut target = copy.clone().into_os_string();
            target.push(ending);
            copy_data(&beside, &PathBuf::from(target))?;
        }
    }
    Ok(copy)
}

fn open_store(store: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open_with_flags(
        store,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    Ok(connection)
}

/// `std::fs::copy` fails on macOS when it copies another app's extended attributes.
fn copy_data(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let mut target = std::fs::File::create(to)?;
    io::copy(&mut source, &mut target).map(drop)
}

fn read_source(
    source: &SignInSource,
    working: &Path,
    site: Option<&str>,
) -> Result<Vec<Cookie>, CopyError> {
    if source.protected {
        return Err(CopyError::Protected(source.name.clone()));
    }
    let cookies = match &source.kind {
        Kind::Chromium(family) => chromium::read(family, &source.folder, working, site),
        Kind::Firefox => firefox::read(&source.folder, working, site),
        Kind::Safari => safari::read(&source.folder, site),
    };
    cookies.map_err(|error| match error {
        CopyError::NoAccess(_) => CopyError::NoAccess(source.name.clone()),
        CopyError::Locked(_) => CopyError::Locked(source.name.clone()),
        CopyError::Protected(_) => CopyError::Protected(source.name.clone()),
        other => other,
    })
}

fn read_keys(profile: &Path) -> Result<BTreeSet<Key>, CopyError> {
    match std::fs::read(profile.join(COPIED_FILE)) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|error| CopyError::Store(error.to_string()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(error) => Err(error.into()),
    }
}

async fn save_keys(profile: &Path, keys: &impl Serialize) -> Result<(), CopyError> {
    use tokio::io::AsyncWriteExt as _;
    let bytes = serde_json::to_vec(keys).map_err(|error| CopyError::Store(error.to_string()))?;
    let nonce = getrandom::u64().map_err(io::Error::other)?;
    let temporary = profile.join(format!("{COPIED_FILE}.{nonce}.tmp"));
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&temporary).await?;
    let cleanup = std::mem::DropGuard::new(&temporary, |path| drop(std::fs::remove_file(path)));
    file.write_all(&bytes).await?;
    file.flush().await?;
    file.sync_all().await?;
    drop(file);
    tokio::fs::rename(&temporary, profile.join(COPIED_FILE)).await?;
    std::mem::DropGuard::dismiss(cleanup);
    Ok(())
}

pub(crate) async fn add(
    devtools: &Devtools,
    profile: &Path,
    sign_ins: SignIns,
) -> Result<usize, CopyError> {
    let cookies = sign_ins.cookies;
    let mut keys = read_keys(profile)?;
    for part in cookies.chunks(COOKIES_PER_CALL) {
        // A lost reply records an attempted key only. It cannot authorize expiring an existing sign-in.
        let mut batch = Vec::new();
        for cookie in part {
            let mut key = Key {
                domain: cookie.domain.clone(),
                name: cookie.name.clone(),
                path: cookie.path.clone(),
                pending: false,
            };
            if !keys.contains(&key) {
                key.pending = true;
                let fresh = keys.insert(key.clone());
                batch.push((key, fresh));
            }
        }
        if !batch.is_empty() {
            save_keys(profile, &keys).await?;
        }
        let result = devtools
            .call("Storage.setCookies", json!({ "cookies": part }), None)
            .await;
        // Invalid parameters reject the whole batch. A retry can confirm an earlier attempt.
        if !batch.is_empty()
            && (result.is_ok() || matches!(result, Err(Error::InvalidParameters(_))))
        {
            for (mut key, fresh) in batch {
                if fresh || result.is_ok() {
                    keys.remove(&key);
                }
                if result.is_ok() {
                    key.pending = false;
                    keys.insert(key);
                }
            }
            save_keys(profile, &keys).await?;
        }
        result?;
    }
    Ok(sites(cookies.iter().map(|cookie| cookie.domain.as_str())))
}

pub(crate) async fn remove(devtools: &Devtools, profile: &Path) -> Result<usize, CopyError> {
    let (pending, keys): (Vec<_>, Vec<_>) =
        read_keys(profile)?.into_iter().partition(|key| key.pending);
    for part in keys.chunks(COOKIES_PER_CALL) {
        let cookies: Vec<_> = part
            .iter()
            .map(|key| {
                json!({
                    "name": key.name,
                    "value": "",
                    "secure": true,
                    "httpOnly": true,
                    "domain": key.domain,
                    "path": key.path,
                    "expires": GONE,
                })
            })
            .collect();
        devtools
            .call("Storage.setCookies", json!({ "cookies": cookies }), None)
            .await?;
    }
    if !pending.is_empty() {
        if !keys.is_empty() {
            save_keys(profile, &pending).await?;
        }
        return Err(CopyError::Unconfirmed);
    }
    if !keys.is_empty() {
        tokio::fs::remove_file(profile.join(COPIED_FILE)).await?;
    }
    Ok(sites(keys.iter().map(|key| key.domain.as_str())))
}
