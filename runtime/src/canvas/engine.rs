use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use aws_lc_rs::{
    digest::{Context, SHA256},
    signature::{ED25519, UnparsedPublicKey},
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use shared_browser::{Browsers, Privacy, Settings};
use tokio::io::AsyncWriteExt as _;
use tokio_util::task::AbortOnDropHandle;

use super::browser::KEPT_PROFILE;
use crate::{protocol::BrowserCopyScope, text::Text};

const ENGINE_PROGRAM_VARIABLE: &str = "KODOSI_BROWSER_ENGINE";
const LINK: u32 = shared_browser::link::VERSION;
const FEEDS: &str = "https://updates.kodosi.com/browser";
const FEED_KEY: &str = "6eh21KvaRNcq4kfPMxINLLm+OsMXLgIT6VWfYlU3fow=";
const MOST_FEED: usize = 64 * 1024;
const MOST_ARCHIVE: u64 = 1024 * 1024 * 1024;
const LOOK_LIMIT: Duration = Duration::from_secs(30);
const LOOK_EVERY: Duration = Duration::from_hours(24);
fn no_engine() -> Text {
    text!("Kodosi could not get its browser. Check the network and open it again.")
}

fn not_for_this_computer() -> Text {
    text!("Kodosi has no browser for this computer yet.")
}

const CURRENT: &str = "current.json";
const ARCHIVE: &str = "engine.tar.gz";
const READING: &str = "sign-in-copy";
const SETTINGS: &str = "settings.json";

#[derive(Debug, Deserialize)]
struct Feed {
    version: String,
    link: u32,
    engines: HashMap<String, Engine>,
}

#[derive(Debug, Deserialize)]
struct Engine {
    url: String,
    sha256: String,
    program: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Current {
    version: String,
    program: String,
    link: u32,
}

// The worker that unpacks an archive can outlive a cancelled open. Keep its
// place in the installation queue until it has finished publishing the result.
struct Installation {
    engines: PathBuf,
    _exclusive: tokio::sync::OwnedMutexGuard<()>,
}

pub(crate) struct BrowserStatus {
    pub(crate) sources: Vec<shared_browser::SignInSource>,
    pub(crate) sites: usize,
    pub(crate) engine: Option<String>,
    pub(crate) getting: Option<u8>,
    pub(crate) privacy: Privacy,
}

pub(crate) struct BrowserHost {
    folder: PathBuf,
    isolated: bool,
    browsers: OnceLock<Browsers>,
    updating: OnceLock<AbortOnDropHandle<()>>,
    installing: Arc<tokio::sync::Mutex<()>>,
    getting: Mutex<Option<u8>>,
    initial_privacy: Mutex<Privacy>,
    choosing: tokio::sync::Mutex<()>,
}

impl BrowserHost {
    pub(crate) fn new(data_root: &Path, isolated: bool) -> Arc<Self> {
        let folder = data_root.join("browser");
        let privacy = std::fs::read(folder.join(SETTINGS))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Privacy>(&bytes).ok())
            .map(Privacy::normalized)
            .unwrap_or_default();
        Arc::new(Self {
            folder,
            isolated,
            browsers: OnceLock::new(),
            updating: OnceLock::new(),
            installing: Arc::default(),
            getting: Mutex::default(),
            initial_privacy: Mutex::new(privacy),
            choosing: tokio::sync::Mutex::new(()),
        })
    }

    pub(super) async fn browsers(
        self: &Arc<Self>,
        progress: impl Fn(u8) + Send,
    ) -> Result<&Browsers, Text> {
        if let Some(browsers) = self.browsers.get() {
            return Ok(browsers);
        }
        let installation = self.installation().await;
        if let Some(browsers) = self.browsers.get() {
            return Ok(browsers);
        }
        if let Some(program) = on_disk() {
            return Ok(self.start(program));
        }
        let (program, delay) =
            if let Some((version, program)) = installed(&installation.engines).await {
                remove_others(&installation.engines, &version).await;
                (program, Duration::ZERO)
            } else {
                // Installation already checked the signed feed.
                (self.download(&installation, progress).await?, LOOK_EVERY)
            };
        let browsers = self.start(program);
        self.keep_current(delay);
        Ok(browsers)
    }

    fn start(self: &Arc<Self>, program: PathBuf) -> &Browsers {
        let initial = self
            .initial_privacy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let owner = Arc::downgrade(self);
        self.browsers.get_or_init(|| {
            Browsers::new(Settings {
                engine: program,
                profiles: self.profiles(),
                system_keychain: !self.isolated,
                privacy: initial.clone(),
                on_privacy: Some(Arc::new(move |_| {
                    if let Some(host) = owner.upgrade() {
                        tokio::spawn(async move {
                            let _one = host.choosing.lock().await;
                            if let Err(problem) = host.save_privacy(&host.privacy()).await {
                                tracing::warn!(%problem, "could not save browser settings");
                            }
                        });
                    }
                })),
            })
        })
    }

    async fn installation(&self) -> Arc<Installation> {
        Arc::new(Installation {
            engines: self.engines(),
            _exclusive: Arc::clone(&self.installing).lock_owned().await,
        })
    }

    async fn download(
        &self,
        installation: &Arc<Installation>,
        progress: impl Fn(u8) + Send,
    ) -> Result<PathBuf, Text> {
        let _reset = DownloadProgress(self);
        install(Arc::clone(installation), move |part| {
            self.tell(Some(part));
            progress(part);
        })
        .await
    }

    fn tell(&self, part: Option<u8>) {
        *self
            .getting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = part;
    }

    fn getting(&self) -> Option<u8> {
        *self
            .getting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) async fn get(&self) -> Result<(), Text> {
        if on_disk().is_some() {
            return Ok(());
        }
        let installation = self.installation().await;
        let program = self.download(&installation, |_| {}).await?;
        if let Some(browsers) = self.browsers.get() {
            browsers.use_engine(program);
        }
        Ok(())
    }

    fn keep_current(self: &Arc<Self>, delay: Duration) {
        self.updating.get_or_init(|| {
            let owner = Arc::downgrade(self);
            AbortOnDropHandle::new(tokio::spawn(async move {
                let mut timer =
                    tokio::time::interval_at(tokio::time::Instant::now() + delay, LOOK_EVERY);
                timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    timer.tick().await;
                    let Some(host) = owner.upgrade() else { return };
                    if let Err(problem) = host.get().await {
                        tracing::debug!(%problem, "no newer browser now");
                    }
                }
            }))
        });
    }

    fn engines(&self) -> PathBuf {
        self.folder.join("engine")
    }

    fn profiles(&self) -> PathBuf {
        self.folder.join("profiles")
    }

    pub(super) async fn remove_profile(&self, profile: &str) -> Result<(), Text> {
        if let Some(browsers) = self.browsers.get() {
            return browsers
                .remove_profile(profile)
                .await
                .map_err(|problem| Text::plain(problem.to_string()));
        }
        shared_browser::remove_profile_dir(&self.profiles().join(profile))
            .await
            .map_err(|problem| Text::plain(problem.to_string()))
    }

    pub(super) async fn remove_window(&self, profile: &str, window: &str) {
        if let Some(browsers) = self.browsers.get() {
            browsers.remove_window(profile, window).await;
        }
    }

    pub(crate) async fn status(&self) -> BrowserStatus {
        let engine = match on_disk() {
            Some(program) => Some(program.display().to_string()),
            None => installed(&self.engines())
                .await
                .map(|(version, _)| format!("Chromium {version}")),
        };
        let profiles = self.profiles();
        let (sources, sites) = tokio::task::spawn_blocking(move || {
            (
                shared_browser::sign_in_sources(),
                shared_browser::copied_sites(&profiles, KEPT_PROFILE),
            )
        })
        .await
        .unwrap_or_default();
        BrowserStatus {
            sources,
            sites,
            engine,
            getting: self.getting(),
            privacy: self.privacy(),
        }
    }

    fn privacy(&self) -> Privacy {
        self.browsers.get().map_or_else(
            || {
                self.initial_privacy
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone()
            },
            Browsers::privacy,
        )
    }

    async fn save_privacy(&self, privacy: &Privacy) -> Result<(), Text> {
        let file = self.folder.join(SETTINGS);
        let bytes =
            serde_json::to_vec(privacy).map_err(|problem| Text::plain(problem.to_string()))?;
        tokio::task::spawn_blocking(move || kodosi_os::fs::write_private(&file, &bytes))
            .await
            .map_err(std::io::Error::other)
            .flatten()
            .map_err(|problem| Text::plain(problem.to_string()))
    }

    pub(crate) async fn use_privacy(&self, privacy: Privacy) -> Result<(), Text> {
        let _one = self.choosing.lock().await;
        let privacy = privacy.normalized();
        self.save_privacy(&privacy).await?;
        // Serialize the handover to the live browser with its first settings read.
        let running = {
            let mut initial = self
                .initial_privacy
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(running) = self.browsers.get() else {
                *initial = privacy;
                return Ok(());
            };
            running
        };
        running.use_privacy(privacy).await;
        Ok(())
    }

    pub(crate) async fn copy_sign_ins(
        self: &Arc<Self>,
        name: &str,
        scope: &BrowserCopyScope,
    ) -> Result<usize, Text> {
        let site = match scope {
            BrowserCopyScope::Site(domain) => Some(
                sign_in_domain(domain)
                    .ok_or_else(|| text!("Enter a domain such as example.com."))?,
            ),
            BrowserCopyScope::All => None,
        };
        // Copy, forget and clear share the private profile and its record of copied sign-ins.
        let _one = self.choosing.lock().await;
        let sources = shared_browser::sign_in_sources();
        let source = sources
            .iter()
            .find(|source| source.name == name)
            .ok_or_else(|| text!("{name} is not on this computer.", name = name))?;
        let sign_ins = source
            .read(&self.folder.join(READING), site)
            .await
            .map_err(copy_problem)?;
        if sign_ins.is_empty() {
            return Err(match scope {
                BrowserCopyScope::Site(_) => text!(
                    "No sign-ins could be copied for this domain. A site like mail.example.com may use a sign-in saved for example.com."
                ),
                BrowserCopyScope::All => text!("No sign-ins could be copied from this browser."),
            });
        }
        self.browsers(|_| {})
            .await?
            .add_sign_ins(KEPT_PROFILE, sign_ins)
            .await
            .map_err(copy_problem)
    }

    pub(crate) async fn forget_sign_ins(self: &Arc<Self>) -> Result<usize, Text> {
        let _one = self.choosing.lock().await;
        if shared_browser::copied_sites(&self.profiles(), KEPT_PROFILE) == 0 {
            return Ok(0);
        }
        self.browsers(|_| {})
            .await?
            .remove_copied_sign_ins(KEPT_PROFILE)
            .await
            .map_err(|problem| Text::plain(problem.to_string()))
    }

    pub(crate) async fn clear(&self) -> Result<(), Text> {
        let _one = self.choosing.lock().await;
        self.remove_profile(KEPT_PROFILE).await
    }

    pub(crate) async fn close(&self) {
        if let Some(task) = self.updating.get() {
            task.abort();
        }
        if let Some(browsers) = self.browsers.get() {
            browsers.close().await;
        }
    }
}

struct DownloadProgress<'a>(&'a BrowserHost);

impl Drop for DownloadProgress<'_> {
    fn drop(&mut self) {
        self.0.tell(None);
    }
}

fn on_disk() -> Option<PathBuf> {
    std::env::var_os(ENGINE_PROGRAM_VARIABLE).map(PathBuf::from)
}

fn sign_in_domain(input: &str) -> Option<String> {
    let domain = input.trim();
    if domain.len() > 1024 || domain.contains('%') {
        return None;
    }
    let host = url::Host::parse(domain).ok()?.to_string();
    shared_browser::adblock::normalize_host(&host)
}

fn copy_problem(problem: shared_browser::CopyError) -> Text {
    use shared_browser::CopyError;
    match problem {
        CopyError::NoAccess(name) if cfg!(target_os = "macos") => text!(
            "macOS did not give Kodosi the key of the sign-ins of {name}. Copy again, and allow Kodosi when macOS asks.",
            name = name
        ),
        CopyError::NoAccess(name) => text!(
            "{name} did not give Kodosi the key of its sign-ins.",
            name = name
        ),
        CopyError::Locked(name) => text!(
            "{name} keeps its sign-ins locked on this computer, so sign in on the canvas.",
            name = name
        ),
        CopyError::Protected(name) => text!(
            "macOS lets only apps with Full Disk Access read the sign-ins of {name}.",
            name = name
        ),
        CopyError::Store(error) => text!("The sign-ins could not be read: {error}", error = error),
        CopyError::Browser(error) => Text::plain(error.to_string()),
    }
}

fn platform() -> String {
    let system = match std::env::consts::OS {
        "macos" => "mac",
        other => other,
    };
    let machine = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "x64",
    };
    format!("{system}-{machine}")
}

fn folder_of(version: &str) -> String {
    format!("{version}.noindex")
}

fn usable(file: std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // The host unpacks and owns the program, so it needs the owner execute bit.
        if file.permissions().mode() & 0o100 == 0 {
            return false;
        }
    }
    file.is_file() && file.len() > 0
}

async fn installed(engines: &Path) -> Option<(String, PathBuf)> {
    let text = tokio::fs::read(engines.join(CURRENT)).await.ok()?;
    let current: Current = serde_json::from_slice(&text).ok()?;
    let program = engines
        .join(folder_of(&current.version))
        .join(&current.program);
    (current.link == LINK
        && tokio::fs::metadata(shared_browser::engine_executable(&program))
            .await
            .is_ok_and(usable))
    .then_some((current.version, program))
}

async fn install(
    installation: Arc<Installation>,
    progress: impl Fn(u8) + Send,
) -> Result<PathBuf, Text> {
    let client = reqwest::Client::builder()
        .connect_timeout(LOOK_LIMIT)
        .read_timeout(LOOK_LIMIT)
        .build()
        .map_err(|_| no_engine())?;
    let feed = feed(&client).await?;
    if let Some(program) = kept(&installation.engines, &feed.version).await {
        return Ok(program);
    }
    let engine = feed
        .engines
        .get(&platform())
        .ok_or_else(not_for_this_computer)?;
    let engines = installation.engines.clone();
    let stage = tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&engines)?;
        tempfile::Builder::new()
            .suffix(".noindex")
            .tempdir_in(engines)
    })
    .await
    .map_err(|_| no_engine())?
    .map_err(|_| no_engine())?;
    download(&client, engine, &stage.path().join(ARCHIVE), progress).await?;
    let current = Current {
        version: feed.version,
        program: engine.program.clone(),
        link: LINK,
    };
    tokio::task::spawn_blocking(move || activate(&installation.engines, stage.path(), &current))
        .await
        .map_err(|_| no_engine())?
        .map_err(|_| no_engine())
}

/// A valid signature does not prove freshness, so the update site could replay an older feed.
async fn kept(engines: &Path, offered: &str) -> Option<PathBuf> {
    let (version, program) = installed(engines).await?;
    (!newer(offered, &version)).then_some(program)
}

fn newer(offered: &str, installed: &str) -> bool {
    order(offered) > order(installed)
}

fn order(version: &str) -> Option<(Vec<u64>, Vec<u64>)> {
    let (chromium, browser) = version.split_once('-')?;
    let fields = |part: &str| {
        part.split('.')
            .map(|field| field.parse().ok())
            .collect::<Option<Vec<u64>>>()
    };
    Some((fields(browser)?, fields(chromium)?))
}

async fn feed(client: &reqwest::Client) -> Result<Feed, Text> {
    let address = format!("{FEEDS}/{LINK}/engine.json");
    let bytes = get(client, &address).await?;
    let signature = get(client, &format!("{address}.sig")).await?;
    let text = std::str::from_utf8(&signature).map_err(|_| no_engine())?;
    check_signature(&bytes, text.trim())?;
    read_feed(&bytes)
}

/// The signature does not cover the feed's URL, so the signed `link` field identifies the feed.
fn read_feed(bytes: &[u8]) -> Result<Feed, Text> {
    let feed: Feed = serde_json::from_slice(bytes).map_err(|_| no_engine())?;
    if feed.link == LINK {
        Ok(feed)
    } else {
        Err(not_for_this_computer())
    }
}

async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, Text> {
    let response = client
        .get(url)
        .timeout(LOOK_LIMIT)
        .send()
        .await
        .map_err(|_| no_engine())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(not_for_this_computer());
    }
    let mut response = response.error_for_status().map_err(|_| no_engine())?;
    if response
        .content_length()
        .is_some_and(|size| size > MOST_FEED as u64)
    {
        return Err(no_engine());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| no_engine())? {
        if chunk.len() > MOST_FEED - bytes.len() {
            return Err(no_engine());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn check_signature(feed: &[u8], signature: &str) -> Result<(), Text> {
    let decode = |text: &str| base64::engine::general_purpose::STANDARD.decode(text);
    let key = decode(FEED_KEY).map_err(|_| no_engine())?;
    let signature = decode(signature).map_err(|_| no_engine())?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(feed, &signature)
        .map_err(|_| no_engine())
}

async fn download(
    client: &reqwest::Client,
    engine: &Engine,
    to: &Path,
    progress: impl Fn(u8) + Send,
) -> Result<(), Text> {
    let mut response = client
        .get(&engine.url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| no_engine())?;
    let total = response.content_length().unwrap_or(0);
    if total > MOST_ARCHIVE {
        return Err(no_engine());
    }
    let mut file = tokio::fs::File::create(to).await.map_err(|_| no_engine())?;
    let mut digest = Context::new(&SHA256);
    let mut got: u64 = 0;
    let mut told = 0;
    while let Some(part) = response.chunk().await.map_err(|_| no_engine())? {
        got += part.len() as u64;
        if got > MOST_ARCHIVE {
            return Err(no_engine());
        }
        digest.update(&part);
        file.write_all(&part).await.map_err(|_| no_engine())?;
        if let Some(percent) = (got * 100).checked_div(total)
            && let Ok(part_done) = u8::try_from(percent)
            && part_done != told
        {
            told = part_done;
            progress(told);
        }
    }
    file.flush().await.map_err(|_| no_engine())?;
    let found = crate::hex::hex(digest.finish().as_ref());
    (found == engine.sha256).ok_or_else(no_engine)
}

fn activate(engines: &Path, stage: &Path, current: &Current) -> std::io::Result<PathBuf> {
    let unpacking = stage.join("unpacked");
    let archive = std::fs::File::open(stage.join(ARCHIVE))?;
    tar::Archive::new(flate2::read::GzDecoder::new(archive)).unpack(&unpacking)?;
    let binary = shared_browser::engine_executable(&unpacking.join(&current.program));
    if !usable(std::fs::metadata(binary)?) {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let folder = engines.join(folder_of(&current.version));
    let marker = serde_json::to_vec(current)?;
    // Only a failed installation or a different link can occupy this slot.
    // Keep the running version in its own folder until the next cold launch.
    if folder.try_exists()? {
        std::fs::rename(&folder, stage.join("previous"))?;
    }
    std::fs::rename(unpacking, &folder)?;
    kodosi_os::fs::write_private(&engines.join(CURRENT), &marker)?;
    Ok(folder.join(&current.program))
}

async fn remove_others(engines: &Path, version: &str) {
    let Ok(mut entries) = tokio::fs::read_dir(engines).await else {
        return;
    };
    let current = folder_of(version);
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        if name == *current || name == CURRENT {
            continue;
        }
        if entry.path().is_dir() {
            drop(tokio::fs::remove_dir_all(entry.path()).await);
        } else {
            drop(tokio::fs::remove_file(entry.path()).await);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_program(path: &Path) {
        std::fs::write(path, b"program").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    fn browser_at(root: &Path) -> Arc<BrowserHost> {
        let host = BrowserHost::new(root, true);
        host.start(root.join("browser-fixture"));
        host
    }

    #[tokio::test]
    async fn a_new_canvas_keeps_the_browser_choice_while_the_disk_write_waits() {
        let root = tempfile::tempdir().unwrap();
        let host = browser_at(root.path());
        let browsers = host.browsers.get().unwrap();
        let changed = Privacy {
            adblock: false,
            ..Privacy::default()
        };
        browsers.use_privacy(changed.clone()).await;
        let same = host.browsers(|_| unreachable!()).await.unwrap();
        assert_eq!(same.privacy(), changed);
        assert_eq!(host.privacy(), changed);
    }

    #[tokio::test]
    async fn the_privacy_callback_does_not_keep_the_browser_alive_after_shutdown() {
        let root = tempfile::tempdir().unwrap();
        let host = browser_at(root.path());
        let owner = Arc::downgrade(&host);
        host.keep_current(LOOK_EVERY);
        tokio::task::yield_now().await;
        host.close().await;
        drop(host);
        assert!(owner.upgrade().is_none());
    }

    #[tokio::test]
    async fn installation_owns_the_update_until_its_worker_exits_and_progress_ends_on_cancel() {
        let root = tempfile::tempdir().unwrap();
        let host = BrowserHost::new(root.path(), true);
        let download = async {
            let installation = host.installation().await;
            let _reset = DownloadProgress(&host);
            host.tell(Some(41));
            std::future::pending::<()>().await;
            drop(installation);
        };
        {
            let mut pending = std::pin::pin!(download);
            assert!(futures_util::poll!(&mut pending).is_pending());
            assert_eq!(host.getting(), Some(41));
        }
        assert_eq!(host.getting(), None);
        let taking = host.installation().await;
        let worker = Arc::clone(&taking);
        drop(taking);
        assert!(host.installing.try_lock().is_err());
        drop(worker);
        assert!(host.installing.try_lock().is_ok());
    }

    #[tokio::test]
    async fn an_archive_without_a_length_does_not_announce_completion_on_its_first_chunk() {
        use tokio::io::{AsyncBufReadExt as _, BufReader};
        let fixture = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let engine = Engine {
            program: "test".into(),
            url: format!("http://{}/archive", fixture.local_addr().unwrap()),
            sha256: crate::hex::hex(aws_lc_rs::digest::digest(&SHA256, b"abcdef").as_ref()),
        };
        let answer = async {
            let (client, _) = fixture.accept().await.unwrap();
            let mut reader = BufReader::new(client);
            let mut line = String::new();
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            reader.get_mut().write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n"
            ).await.unwrap();
        };
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join(ARCHIVE);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (_, result) = tokio::join!(
            answer,
            download(&client, &engine, &file, |_| panic!("unknown percentage"))
        );
        result.unwrap();
        assert_eq!(std::fs::read(file).unwrap(), b"abcdef");
    }

    #[test]
    fn sign_in_domains_are_canonical_and_never_treated_as_patterns() {
        assert_eq!(
            sign_in_domain(" Example.COM. ").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            sign_in_domain("bücher.test").as_deref(),
            Some("xn--bcher-kva.test")
        );
        for invalid in [
            "",
            " ",
            ".example.com",
            "*",
            "*.example.com",
            "a..b",
            "a b",
            "https://example.com/path",
            "example.com:443",
            "a@b.test",
            "a%2eb.test",
        ] {
            assert!(sign_in_domain(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn a_feed_with_a_wrong_signature_is_refused() {
        let wrong = base64::engine::general_purpose::STANDARD.encode([7_u8; 64]);
        assert!(check_signature(br#"{"version":"1"}"#, &wrong).is_err());
    }

    #[tokio::test]
    async fn an_engine_counts_only_when_its_program_is_there() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(installed(folder.path()).await, None);
        let current = |link: u32| {
            serde_json::json!({ "version": "1.2", "program": "bin/chrome", "link": link })
                .to_string()
        };
        std::fs::write(folder.path().join(CURRENT), current(LINK)).unwrap();
        assert_eq!(installed(folder.path()).await, None);
        std::fs::create_dir_all(folder.path().join("1.2/bin")).unwrap();
        std::fs::write(folder.path().join("1.2/bin/chrome"), "").unwrap();
        assert_eq!(installed(folder.path()).await, None);
        std::fs::create_dir_all(folder.path().join("1.2.noindex/bin")).unwrap();
        let program = folder.path().join("1.2.noindex/bin/chrome");
        std::fs::create_dir(&program).unwrap();
        assert_eq!(installed(folder.path()).await, None);
        std::fs::remove_dir(&program).unwrap();
        #[cfg(unix)]
        {
            std::fs::write(&program, b"no execute permission").unwrap();
            assert!(installed(folder.path()).await.is_none());
        }
        write_program(&program);
        assert_eq!(
            installed(folder.path()).await,
            Some((
                "1.2".to_owned(),
                folder.path().join("1.2.noindex/bin/chrome")
            ))
        );
        std::fs::write(folder.path().join(CURRENT), current(LINK + 1)).unwrap();
        assert_eq!(installed(folder.path()).await, None);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn an_app_bundle_needs_its_embedded_program() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = folder.path().join("1.2.noindex/Kodosi Browser.app");
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        std::fs::write(
            folder.path().join(CURRENT),
            serde_json::json!({
                "version":"1.2", "program":"Kodosi Browser.app", "link":LINK,
            })
            .to_string(),
        )
        .unwrap();
        assert!(installed(folder.path()).await.is_none());
        let binary = bundle.join("Contents/MacOS/Kodosi Browser");
        std::fs::write(&binary, b"").unwrap();
        assert!(installed(folder.path()).await.is_none());
        write_program(&binary);
        assert_eq!(installed(folder.path()).await.unwrap().1, bundle);
    }

    #[test]
    fn a_browser_with_a_higher_number_of_its_own_is_newer_on_any_chromium() {
        let installed = "156.0.8078.96-0.1.3";
        assert!(newer("156.0.8078.80-0.1.4", installed));
        assert!(newer("157.0.7000.1-0.1.3", installed));
        assert!(newer("156.0.8078.96-0.1.10", "156.0.8078.96-0.1.9"));
        assert!(!newer(installed, installed));
        assert!(!newer("157.0.7000.1-0.1.2", installed));
        assert!(!newer("156.0.8078.80-0.1.3", installed));
        assert!(!newer("157.0.7000.1", installed));
        assert!(!newer("157.0.x.1-0.1.4", installed));
        assert!(newer(installed, "1.2"));
    }

    #[tokio::test]
    async fn an_earlier_or_equal_feed_keeps_the_installed_engine() {
        let folder = tempfile::tempdir().unwrap();
        let version = "156.0.8078.96-0.1.3";
        let earlier = "156.0.8078.80-0.1.2";
        assert_eq!(kept(folder.path(), earlier).await, None);
        let program = folder.path().join(folder_of(version)).join("bin/chrome");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        write_program(&program);
        let current = |link: u32| {
            serde_json::json!({ "version": version, "program": "bin/chrome", "link": link })
                .to_string()
        };
        std::fs::write(folder.path().join(CURRENT), current(LINK)).unwrap();
        for offered in [earlier, "157.0.7000.1-0.1.2", version] {
            assert_eq!(
                kept(folder.path(), offered).await,
                Some(program.clone()),
                "{offered}"
            );
        }
        assert_eq!(kept(folder.path(), "156.0.8078.80-0.1.4").await, None);
        std::fs::write(folder.path().join(CURRENT), current(LINK + 1)).unwrap();
        assert_eq!(kept(folder.path(), earlier).await, None);
    }

    #[test]
    fn a_feed_of_another_version_of_the_link_gives_no_browser() {
        let feed = |link: u32| {
            serde_json::json!({ "version": "1.2", "link": link, "engines": {} }).to_string()
        };
        assert_eq!(
            read_feed(feed(LINK).as_bytes()).map(|feed| feed.version),
            Ok("1.2".to_owned())
        );
        assert_eq!(
            read_feed(feed(LINK + 1).as_bytes()).map(|feed| feed.version),
            Err(not_for_this_computer())
        );
    }

    #[tokio::test]
    async fn a_new_engine_takes_the_place_of_one_with_its_number_from_another_link() {
        let folder = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir_in(folder.path()).unwrap();
        let archive = stage.path().join(ARCHIVE);
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "bin/chrome", &b"new"[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
        let engine = folder.path().join(folder_of("1.2"));
        std::fs::create_dir_all(engine.join("bin")).unwrap();
        std::fs::write(engine.join("bin/chrome"), "old").unwrap();
        std::fs::write(engine.join("left"), "").unwrap();
        let mut current = Current {
            program: "bin/missing".to_owned(),
            version: "1.2".to_owned(),
            link: LINK,
        };
        assert!(activate(folder.path(), stage.path(), &current).is_err());
        assert_eq!(std::fs::read(engine.join("bin/chrome")).unwrap(), b"old");
        assert!(!folder.path().join(CURRENT).exists());
        current.program = "bin/chrome".to_owned();
        let program = activate(folder.path(), stage.path(), &current).unwrap();
        assert_eq!(installed(folder.path()).await.unwrap().1, program);
        assert_eq!(std::fs::read(engine.join("bin/chrome")).unwrap(), b"new");
        assert!(!engine.join("left").exists());
    }
}
