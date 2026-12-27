//! The browser of this computer: the engine that runs it, its settings and the sign-ins it keeps.

mod install;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use shared_browser::{Browsers, Privacy, Settings};
use tokio::sync::{Mutex, OnceCell, watch};
use tokio_util::task::AbortOnDropHandle;

use super::profiles;
use crate::{
    canvas::{BrowserCopyScope, BrowserSource, BrowserStatus},
    saver::Saver,
    text::Text,
};

use install::Installer;

const ENGINE_PROGRAM_VARIABLE: &str = "KODOSI_BROWSER_ENGINE";
const LOOK_EVERY: Duration = Duration::from_hours(24);
const READING: &str = "sign-in-copy";
const SETTINGS: &str = "settings.json";

pub(crate) struct BrowserHost {
    folder: PathBuf,
    profiles: PathBuf,
    browsers: Arc<Browsers>,
    installer: Arc<Installer>,
    settings: Arc<Saver>,
    /// Set once the browsers have a program. Holds the daily look for a newer one.
    ready: OnceCell<Option<AbortOnDropHandle<()>>>,
    /// One change of the kept sign-ins at a time.
    changing: Mutex<()>,
}

impl BrowserHost {
    pub(crate) fn new(data_root: &Path, isolated: bool) -> Self {
        let folder = data_root.join("browser");
        let profiles = profiles::folder(data_root);
        let (privacy, settings) =
            Saver::load::<Privacy>(folder.join(SETTINGS), "the settings of the browser");
        let settings = Arc::new(settings);
        let saver = Arc::clone(&settings);
        let browsers = Browsers::new(Settings {
            engine: PathBuf::new(),
            profiles: profiles.clone(),
            system_keychain: !isolated,
            privacy,
            on_privacy: Some(Arc::new(move |privacy| saver.save_json(&privacy))),
        });
        Self {
            browsers: Arc::new(browsers),
            installer: Arc::new(Installer::new(folder.join("engine"))),
            folder,
            profiles,
            settings,
            ready: OnceCell::new(),
            changing: Mutex::new(()),
        }
    }

    /// The browsers, once there is a program that runs them.
    pub(super) async fn browsers(&self) -> Result<&Browsers, Text> {
        let prepare = async || {
            if let Some(program) = own_program() {
                self.browsers.use_engine(program);
                return Ok(None);
            }
            let (program, newest) = self.installer.program().await?;
            self.browsers.use_engine(program);
            let delay = if newest { LOOK_EVERY } else { Duration::ZERO };
            Ok(Some(self.look_each_day(delay)))
        };
        self.ready.get_or_try_init(prepare).await?;
        Ok(&self.browsers)
    }

    fn look_each_day(&self, delay: Duration) -> AbortOnDropHandle<()> {
        let (installer, browsers) = (Arc::clone(&self.installer), Arc::clone(&self.browsers));
        AbortOnDropHandle::new(tokio::spawn(async move {
            let start = tokio::time::Instant::now() + delay;
            let mut timer = tokio::time::interval_at(start, LOOK_EVERY);
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                match installer.newest().await {
                    Ok(program) => browsers.use_engine(program),
                    Err(problem) => tracing::debug!(%problem, "no newer browser now"),
                }
            }
        }))
    }

    /// Gets the newest browser, unless this computer was told which one to use.
    pub(crate) async fn get(&self) -> Result<(), Text> {
        if own_program().is_none() {
            self.browsers.use_engine(self.installer.newest().await?);
        }
        Ok(())
    }

    /// How much of a new engine is here, while it comes.
    pub(super) fn getting(&self) -> watch::Receiver<Option<u8>> {
        self.installer.getting()
    }

    pub(super) async fn remove_profile(&self, profile: &str) -> Result<(), Text> {
        let removed = self.browsers.remove_profile(profile).await;
        removed.map_err(|problem| Text::plain(problem.to_string()))
    }

    /// Forgets a window that is gone, whichever profile it had.
    pub(super) async fn forget_window(&self, window: &str) {
        for profile in [profiles::KEPT, window] {
            self.browsers.remove_window(profile, window).await;
        }
    }

    pub(crate) async fn status(&self) -> Result<BrowserStatus, Text> {
        let engine = match own_program() {
            Some(program) => Some(program.display().to_string()),
            None => (self.installer.version().await).map(|version| format!("Chromium {version}")),
        };
        let profiles = self.profiles.clone();
        let (sources, sites) = tokio::task::spawn_blocking(move || {
            let sources = shared_browser::sign_in_sources().into_iter();
            let sources = sources.map(|source| BrowserSource {
                name: source.name,
                browser: source.browser.to_owned(),
                protected: source.protected,
            });
            (
                sources.collect(),
                shared_browser::copied_sites(&profiles, profiles::KEPT),
            )
        })
        .await
        .map_err(|problem| Text::plain(problem.to_string()))?;
        let privacy = self.browsers.privacy();
        Ok(BrowserStatus {
            sources,
            sites: sites.map_err(copy_problem)? as u64,
            engine,
            getting: *self.getting().borrow(),
            form_predictions: privacy.form_predictions,
            cross_site_cookies: privacy.cross_site_cookies,
            adblock: privacy.adblock,
            excluded_hosts: privacy.excluded_hosts,
        })
    }

    pub(crate) async fn use_privacy(&self, privacy: Privacy) {
        self.browsers.use_privacy(privacy).await;
        self.settings.save_json(&self.browsers.privacy());
    }

    pub(crate) async fn copy_sign_ins(
        &self,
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
        let _one = self.changing.lock().await;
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
        self.browsers()
            .await?
            .add_sign_ins(profiles::KEPT, sign_ins)
            .await
            .map_err(copy_problem)
    }

    pub(crate) async fn forget_sign_ins(&self) -> Result<usize, Text> {
        let _one = self.changing.lock().await;
        if shared_browser::copied_sites(&self.profiles, profiles::KEPT).map_err(copy_problem)? == 0
        {
            return Ok(0);
        }
        self.browsers()
            .await?
            .remove_copied_sign_ins(profiles::KEPT)
            .await
            .map_err(copy_problem)
    }

    pub(crate) async fn clear(&self) -> Result<(), Text> {
        let _one = self.changing.lock().await;
        self.remove_profile(profiles::KEPT).await
    }

    pub(crate) async fn close(&self) {
        if let Some(Some(looking)) = self.ready.get() {
            looking.abort();
        }
        self.browsers.close().await;
        self.settings.saved().await;
    }
}

/// The program that a developer or a test runs instead of an installed one.
fn own_program() -> Option<PathBuf> {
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
            "macOS denied access to the key for {name} sign-ins. Try copying again and allow access when macOS asks.",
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
        CopyError::Unconfirmed => text!(
            "The browser did not confirm the copy. Copy those sign-ins again before removing them, or clear all browsing data."
        ),
        CopyError::Store(error) => text!("The sign-ins could not be read: {error}", error = error),
        CopyError::Browser(error) => Text::plain(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_domains_are_canonical_and_never_treated_as_patterns() {
        for (written, domain) in [
            (" Example.COM. ", Some("example.com")),
            ("bücher.test", Some("xn--bcher-kva.test")),
            ("", None),
            (".example.com", None),
            ("*.example.com", None),
            ("https://example.com/path", None),
            ("example.com:443", None),
            ("a@b.test", None),
            ("a%2eb.test", None),
        ] {
            assert_eq!(sign_in_domain(written).as_deref(), domain, "{written}");
        }
    }
}
