pub mod adblock;
pub mod link;
mod message;

pub use message::{
    Adblock, Chooser, Dialog, DialogKind, Download, Menu, MenuContext, MenuItem, Pointer, State,
    Tab, Viewer,
};

#[cfg(feature = "host")]
mod devtools;
#[cfg(feature = "host")]
mod driver;
#[cfg(feature = "host")]
mod engine;
#[cfg(feature = "host")]
mod input;
#[cfg(feature = "host")]
mod page;
#[cfg(feature = "host")]
mod sign_ins;
#[cfg(feature = "host")]
mod socket;
#[cfg(feature = "host")]
mod window;

#[cfg(feature = "host")]
pub use driver::Driver;
#[cfg(feature = "host")]
pub use engine::engine_executable;
#[cfg(feature = "host")]
pub use host::{
    Browsers, Error, Place, Privacy, SavePrivacy, Settings, profile_cache, remove_profile_dir,
};
#[cfg(feature = "host")]
pub use page::HostPage;
#[cfg(feature = "host")]
pub use sign_ins::{CopyError, SignInSource, SignIns, copied_sites, sign_in_sources};
#[cfg(feature = "host")]
pub use window::{Pipe, Window};

#[cfg(feature = "host")]
mod host {
    use std::{
        collections::HashMap,
        io,
        path::{Component, Path, PathBuf},
        sync::{Arc, PoisonError, RwLock},
    };

    use serde::{Deserialize, Serialize};
    use tokio::sync::{Mutex, watch};

    use crate::{
        engine::Engine,
        page::HostPage,
        sign_ins::{self, CopyError, SignIns},
        window::Window,
    };

    pub type SavePrivacy = Arc<dyn Fn(Privacy) + Send + Sync>;

    #[derive(Debug, thiserror::Error)]
    pub enum Error {
        #[error("The browser did not start: {0}")]
        Engine(String),
        #[error("The browser stopped.")]
        Stopped,
        #[error("The message of the browser is not valid.")]
        Malformed,
        #[error(transparent)]
        Io(#[from] io::Error),
    }

    #[derive(Clone)]
    pub struct Settings {
        pub engine: PathBuf,
        pub profiles: PathBuf,
        pub system_keychain: bool,
        pub privacy: Privacy,
        pub on_privacy: Option<SavePrivacy>,
    }

    const fn default_adblock() -> bool {
        true
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Privacy {
        #[serde(default)]
        pub form_predictions: bool,
        #[serde(default)]
        pub cross_site_cookies: bool,
        #[serde(default = "default_adblock")]
        pub adblock: bool,
        #[serde(default)]
        pub excluded_hosts: Vec<String>,
    }

    impl Default for Privacy {
        fn default() -> Self {
            Self {
                form_predictions: false,
                cross_site_cookies: false,
                adblock: true,
                excluded_hosts: Vec::new(),
            }
        }
    }

    impl Privacy {
        pub fn normalized(mut self) -> Self {
            self.excluded_hosts = crate::adblock::normalize_hosts(self.excluded_hosts);
            self
        }

        pub fn needs_restart(&self, other: &Self) -> bool {
            self.form_predictions != other.form_predictions
                || self.cross_site_cookies != other.cross_site_cookies
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct AdblockConfig {
        pub(crate) enabled: bool,
        pub(crate) excluded: Vec<String>,
    }

    impl AdblockConfig {
        pub(crate) fn from_privacy(privacy: &Privacy) -> Self {
            Self {
                enabled: privacy.adblock,
                excluded: privacy.excluded_hosts.clone(),
            }
        }

        pub(crate) fn state_for(&self, address: Option<&str>) -> crate::message::Adblock {
            let paused = self.enabled
                && address
                    .and_then(crate::adblock::page_host)
                    .is_some_and(|host| self.excluded.binary_search(&host).is_ok());
            crate::message::Adblock {
                enabled: self.enabled,
                paused,
            }
        }
    }

    pub(crate) struct AdblockControl {
        privacy: RwLock<Privacy>,
        adblock: watch::Sender<AdblockConfig>,
        on_privacy: Option<SavePrivacy>,
    }

    impl AdblockControl {
        pub(crate) fn new(privacy: Privacy, on_privacy: Option<SavePrivacy>) -> Self {
            let privacy = privacy.normalized();
            let adblock = watch::Sender::new(AdblockConfig::from_privacy(&privacy));
            Self {
                privacy: RwLock::new(privacy),
                adblock,
                on_privacy,
            }
        }

        pub(crate) fn privacy(&self) -> Privacy {
            self.privacy
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        pub(crate) fn watch(&self) -> watch::Receiver<AdblockConfig> {
            self.adblock.subscribe()
        }

        pub(crate) fn replace(&self, privacy: Privacy) -> (Privacy, Privacy) {
            let privacy = privacy.normalized();
            let next_adblock = AdblockConfig::from_privacy(&privacy);
            let earlier = std::mem::replace(
                &mut *self.privacy.write().unwrap_or_else(PoisonError::into_inner),
                privacy.clone(),
            );
            self.adblock.send_if_modified(|current| {
                if *current == next_adblock {
                    false
                } else {
                    *current = next_adblock;
                    true
                }
            });
            (earlier, privacy)
        }

        pub(crate) fn change(&self, site: Option<&str>, enabled: bool) -> Option<AdblockConfig> {
            let (updated, config) = {
                let mut privacy = self.privacy.write().unwrap_or_else(PoisonError::into_inner);
                let changed = match site {
                    Some(host) => {
                        let host = crate::adblock::normalize_host(host)?;
                        if enabled {
                            let before = privacy.excluded_hosts.len();
                            privacy.excluded_hosts.retain(|known| known != &host);
                            privacy.excluded_hosts.len() != before
                        } else if privacy.excluded_hosts.binary_search(&host).is_err()
                            && privacy.excluded_hosts.len() < crate::adblock::MOST_EXCLUDED_HOSTS
                        {
                            privacy.excluded_hosts.push(host);
                            privacy.excluded_hosts.sort();
                            true
                        } else {
                            false
                        }
                    }
                    None => std::mem::replace(&mut privacy.adblock, enabled) != enabled,
                };
                if !changed {
                    return None;
                }
                let config = AdblockConfig::from_privacy(&privacy);
                (privacy.clone(), config)
            };
            if let Some(save) = &self.on_privacy {
                save(updated);
            }
            self.adblock.send_if_modified(|current| {
                if *current == config {
                    false
                } else {
                    *current = config.clone();
                    true
                }
            });
            Some(config)
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Place {
        pub profile: String,
        pub window: String,
        pub address: String,
        pub folder: PathBuf,
        pub shared: bool,
    }

    pub struct Browsers {
        program: RwLock<PathBuf>,
        profiles: PathBuf,
        system_keychain: bool,
        adblock: Arc<AdblockControl>,
        shared_adblocks: Mutex<HashMap<String, Arc<AdblockControl>>>,
        engines: Mutex<HashMap<String, Arc<Engine>>>,
        windows: Mutex<HashMap<(String, String), Window>>,
    }

    impl Browsers {
        pub fn new(settings: Settings) -> Self {
            Self {
                program: RwLock::new(settings.engine),
                profiles: settings.profiles,
                system_keychain: settings.system_keychain,
                adblock: Arc::new(AdblockControl::new(settings.privacy, settings.on_privacy)),
                shared_adblocks: Mutex::default(),
                engines: Mutex::default(),
                windows: Mutex::default(),
            }
        }

        pub fn privacy(&self) -> Privacy {
            self.adblock.privacy()
        }

        async fn adblock_for(&self, profile: &str, shared: bool) -> Arc<AdblockControl> {
            if !shared {
                return Arc::clone(&self.adblock);
            }
            let mut shared_adblocks = self.shared_adblocks.lock().await;
            Arc::clone(
                shared_adblocks
                    .entry(profile.to_owned())
                    .or_insert_with(|| {
                        let host = self.adblock.privacy();
                        Arc::new(AdblockControl::new(
                            Privacy {
                                excluded_hosts: Vec::new(),
                                ..host
                            },
                            None,
                        ))
                    }),
            )
        }

        pub async fn open(&self, place: Place) -> Result<Window, Error> {
            let key = (place.profile.clone(), place.window.clone());
            let mut windows = self.windows.lock().await;
            windows.retain(|_, window| window.is_open());
            if let Some(window) = windows.get(&key) {
                return Ok(window.clone());
            }
            let adblock = self.adblock_for(&place.profile, place.shared).await;
            let engine = self.engine(&place.profile, &adblock).await?;
            let window = crate::window::open(engine, &place.address, place.folder, adblock)?;
            windows.insert(key, window.clone());
            drop(windows);
            Ok(window)
        }

        pub async fn remove_window(&self, profile: &str, window: &str) {
            let mut windows = self.windows.lock().await;
            windows.remove(&(profile.to_owned(), window.to_owned()));
            windows.retain(|_, existing| existing.is_open());
        }

        async fn engine(
            &self,
            profile: &str,
            adblock: &Arc<AdblockControl>,
        ) -> Result<Arc<Engine>, Error> {
            let mut engines = self.engines.lock().await;
            if let Some(engine) = engines.get(profile).filter(|engine| !engine.is_stopped()) {
                return Ok(Arc::clone(engine));
            }
            let program = self
                .program
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let privacy = adblock.privacy();
            let engine = Engine::start(
                &program,
                &self.profiles,
                profile,
                self.system_keychain,
                &privacy,
                adblock.watch(),
            )
            .await?;
            engines.insert(profile.to_owned(), Arc::clone(&engine));
            drop(engines);
            Ok(engine)
        }

        pub fn use_engine(&self, program: PathBuf) {
            *self.program.write().unwrap_or_else(PoisonError::into_inner) = program;
        }

        pub async fn use_privacy(&self, privacy: Privacy) {
            let (earlier, privacy) = self.adblock.replace(privacy);
            if !earlier.needs_restart(&privacy) {
                let shared_adblocks = self.shared_adblocks.lock().await;
                for control in shared_adblocks.values() {
                    let mut current = control.privacy();
                    current.adblock = privacy.adblock;
                    control.replace(current);
                }
                return;
            }
            let mut windows = self.windows.lock().await;
            let mut engines = self.engines.lock().await;
            let mut shared_adblocks = self.shared_adblocks.lock().await;
            for window in windows.values() {
                window.restart().await;
            }
            windows.clear();
            drop(windows);
            for engine in engines.values() {
                engine.stop().await;
            }
            engines.clear();
            shared_adblocks.clear();
        }

        pub async fn host_page(
            &self,
            profile: &str,
            folder: PathBuf,
            (width, height): (u32, u32),
            script: &str,
        ) -> Result<HostPage, Error> {
            let engine = self.engine(profile, &self.adblock).await?;
            let page = HostPage::open(Arc::clone(&engine), folder, width, height, script).await;
            if page.is_err() {
                engine.stop_if_idle().await;
            }
            page
        }

        pub async fn add_sign_ins(
            &self,
            profile: &str,
            sign_ins: SignIns,
        ) -> Result<usize, CopyError> {
            let engine = self.engine(profile, &self.adblock).await?;
            let folder = self.profiles.join(profile);
            let added = sign_ins::add(engine.devtools(), &folder, sign_ins).await;
            engine.stop_if_idle().await;
            added
        }

        pub async fn remove_copied_sign_ins(&self, profile: &str) -> Result<usize, CopyError> {
            if sign_ins::copied_sites(&self.profiles, profile) == 0 {
                return Ok(0);
            }
            let engine = self.engine(profile, &self.adblock).await?;
            let folder = self.profiles.join(profile);
            let removed = sign_ins::remove(engine.devtools(), &folder).await;
            engine.stop_if_idle().await;
            removed
        }

        pub async fn remove_profile(&self, profile: &str) -> Result<(), Error> {
            let windows: Vec<Window> = self
                .windows
                .lock()
                .await
                .extract_if(|(owner, _), _| owner == profile)
                .map(|(_, window)| window)
                .collect();
            for window in &windows {
                window.close().await;
            }
            let engine = self.engines.lock().await.remove(profile);
            if let Some(engine) = engine {
                engine.stop().await;
            }
            self.shared_adblocks.lock().await.remove(profile);
            remove_profile_dir(&self.profiles.join(profile)).await?;
            Ok(())
        }

        pub async fn close(&self) {
            let windows = std::mem::take(&mut *self.windows.lock().await);
            for window in windows.values() {
                window.close().await;
            }
            let engines = std::mem::take(&mut *self.engines.lock().await);
            for engine in engines.values() {
                engine.stop().await;
            }
            self.shared_adblocks.lock().await.clear();
        }
    }

    /// Chromium mirrors caches for profiles under the OS config folder into the OS cache folder
    /// (`~/Library/Caches` on macOS, `$XDG_CACHE_HOME` / `~/.cache` on Linux).
    pub fn profile_cache(path: &Path) -> Option<PathBuf> {
        let (config, cache) = os_cache_roots()?;
        profile_cache_in(path, &config, &cache)
    }

    pub async fn remove_profile_dir(path: &Path) -> io::Result<()> {
        remove_profile_dir_with(path, profile_cache(path).as_deref()).await
    }

    async fn remove_profile_dir_with(path: &Path, cache: Option<&Path>) -> io::Result<()> {
        remove_dir_if_present(path).await?;
        if let Some(cache) = cache {
            remove_dir_if_present(cache).await?;
        }
        Ok(())
    }

    async fn remove_dir_if_present(path: &Path) -> io::Result<()> {
        match tokio::fs::remove_dir_all(path).await {
            Err(problem) if problem.kind() != io::ErrorKind::NotFound => Err(problem),
            _ => Ok(()),
        }
    }

    fn profile_cache_in(path: &Path, config: &Path, cache: &Path) -> Option<PathBuf> {
        if config == cache {
            return None;
        }
        let relative = path.strip_prefix(config).ok().or_else(|| {
            let real = std::fs::canonicalize(config).ok()?;
            path.strip_prefix(&real).ok()
        })?;
        let mut components = relative.components();
        let first = components.next()?;
        if !matches!(first, Component::Normal(_))
            || components.any(|component| !matches!(component, Component::Normal(_)))
        {
            return None;
        }
        let candidate = cache.join(relative);
        (candidate != path).then_some(candidate)
    }

    #[cfg(target_os = "macos")]
    fn os_cache_roots() -> Option<(PathBuf, PathBuf)> {
        let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty())?;
        Some((
            home.join("Library/Application Support"),
            home.join("Library/Caches"),
        ))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn os_cache_roots() -> Option<(PathBuf, PathBuf)> {
        let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty())?;
        let xdg = |key: &str, fallback: &str| {
            std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .unwrap_or_else(|| home.join(fallback))
        };
        Some((
            xdg("XDG_CONFIG_HOME", ".config"),
            xdg("XDG_CACHE_HOME", ".cache"),
        ))
    }

    #[cfg(not(unix))]
    fn os_cache_roots() -> Option<(PathBuf, PathBuf)> {
        None
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn profile_cache_maps_nested_profiles_and_refuses_unsafe_paths() {
            let config = Path::new("/home/ana/Library/Application Support");
            let cache = Path::new("/home/ana/Library/Caches");
            assert_eq!(
                profile_cache_in(
                    &config.join("kodosi/browser/profiles/person"),
                    config,
                    cache
                ),
                Some(cache.join("kodosi/browser/profiles/person"))
            );
            assert_eq!(profile_cache_in(config, config, cache), None);
            assert_eq!(
                profile_cache_in(&config.join("kodosi/../other"), config, cache),
                None
            );
            assert_eq!(
                profile_cache_in(Path::new("/tmp/isolated/profiles/person"), config, cache),
                None
            );
            assert_eq!(
                profile_cache_in(
                    &config.join("kodosi/browser/profiles/person"),
                    config,
                    config
                ),
                None
            );
        }

        #[tokio::test]
        async fn removing_a_profile_also_clears_its_mirrored_cache() {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("Application Support");
            let caches = root.path().join("Caches");
            let profile = config.join("kodosi/browser/profiles/person");
            let mirror = profile_cache_in(&profile, &config, &caches).unwrap();
            std::fs::create_dir_all(profile.join("Default")).unwrap();
            std::fs::write(profile.join("Default/Cookies"), b"secret").unwrap();
            std::fs::create_dir_all(mirror.join("Default/Cache")).unwrap();
            std::fs::write(mirror.join("Default/Cache/entry"), b"cached").unwrap();

            remove_profile_dir_with(&profile, Some(&mirror))
                .await
                .unwrap();
            assert!(!profile.exists());
            assert!(!mirror.exists());

            std::fs::create_dir_all(mirror.join("Default/Cache")).unwrap();
            std::fs::write(mirror.join("Default/Cache/entry"), b"leftover").unwrap();
            remove_profile_dir_with(&profile, Some(&mirror))
                .await
                .unwrap();
            assert!(!mirror.exists());
        }
    }
}
