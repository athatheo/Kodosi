mod helper;

use std::{
    path::Path,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use shared_browser::Viewer;
use tokio::sync::watch;

use self::helper::Screens;
use super::{PipeEnds, ScreenAccess, ScreenShown};
use crate::{runtime::saver::Saver, text::Text};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Setting {
    allowed: bool,
}

#[derive(Clone)]
pub(crate) struct ScreenHost(Arc<Shared>);

struct Shared {
    allowed: watch::Sender<bool>,
    available: watch::Sender<bool>,
    virtual_screen: AtomicBool,
    watchable: watch::Sender<bool>,
    saver: Saver,
    screens: Option<Screens>,
}

impl ScreenHost {
    pub(crate) fn new(data_root: &Path, owner: watch::Receiver<Option<String>>) -> Self {
        let file = data_root.join("screen.json");
        let setting: Setting = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let saver = Saver::file(file, "whether the screen is shared");
        let host = Self(Arc::new_cyclic(|host: &Weak<Shared>| {
            let host = Weak::clone(host);
            let screens = Screens::new(data_root, owner, move || {
                if let Some(host) = host.upgrade() {
                    host.stop();
                }
            });
            let allowed = setting.allowed && screens.is_some();
            Shared {
                allowed: watch::channel(allowed).0,
                available: watch::channel(false).0,
                virtual_screen: AtomicBool::new(false),
                watchable: watch::channel(allowed).0,
                saver,
                screens,
            }
        }));
        if host.0.screens.is_some() {
            tokio::spawn(watch_desktop(Arc::downgrade(&host.0)));
        }
        host
    }

    pub(crate) async fn available(&self) -> bool {
        let sharing = if self.0.screens.is_some() {
            desktop_shares().await
        } else {
            None
        };
        self.0.found(sharing)
    }

    pub(crate) fn availability(&self) -> watch::Receiver<bool> {
        self.0.available.subscribe()
    }

    pub(crate) fn allowed(&self) -> watch::Receiver<bool> {
        self.0.allowed.subscribe()
    }

    pub(crate) fn watchable(&self) -> watch::Receiver<bool> {
        self.0.watchable.subscribe()
    }

    pub(crate) async fn shares_a_display(&self) -> bool {
        self.available().await && !self.0.virtual_screen.load(Ordering::Relaxed)
    }

    pub(crate) async fn turn_on(
        &self,
        question: screen::Question,
        vouch: Option<String>,
    ) -> Result<(), Text> {
        if !self.shares_a_display().await {
            return Err(cannot_share());
        }
        let Some(screens) = self.0.screens.clone() else {
            return Ok(());
        };
        if screens.allow(question, vouch).await {
            self.0.set(true);
            screens.ask().await;
        }
        Ok(())
    }

    pub(crate) fn turn_off(&self) {
        self.0.set(false);
        if let Some(screens) = self.0.screens.clone() {
            tokio::spawn(screens.forget());
        }
    }

    pub(crate) async fn access(&self) -> Option<ScreenAccess> {
        if !self.shares_a_display().await {
            return None;
        }
        self.screens().await.ok()?.access().await
    }

    pub(crate) fn keeps_a_desktop(&self) -> bool {
        self.0
            .screens
            .as_ref()
            .is_some_and(Screens::keeps_a_desktop)
    }

    pub(crate) async fn offered(&self) -> Result<(), Text> {
        self.available().await.ok_or_else(cannot_share)
    }

    async fn check(&self) -> Result<(), Text> {
        self.offered().await?;
        self.0.watchable.borrow().ok_or_else(off)
    }

    pub(crate) async fn watch(&self, viewer: Viewer) -> Result<PipeEnds, Text> {
        self.screens().await?.watch(viewer).await
    }

    pub(crate) async fn show(&self, shown: ScreenShown) -> Result<(), Text> {
        self.screens().await?.show(shown).await;
        Ok(())
    }

    pub(crate) async fn close(&self) {
        if let Some(screens) = self.0.screens.clone() {
            screens.stop().await;
        }
        self.0.saver.saved().await;
    }

    async fn screens(&self) -> Result<Screens, Text> {
        self.check().await?;
        self.0.screens.clone().ok_or_else(off)
    }
}

#[cfg(all(test, unix))]
impl ScreenHost {
    pub(crate) fn found(&self, available: bool) {
        self.0.found(available.then_some(Sharing::Display));
    }
}

impl Shared {
    fn found(&self, sharing: Option<Sharing>) -> bool {
        self.virtual_screen
            .store(sharing == Some(Sharing::Virtual), Ordering::Relaxed);
        let available = sharing.is_some();
        self.available
            .send_if_modified(|now| std::mem::replace(now, available) != available);
        self.update_watchable();
        available
    }

    fn set(&self, allowed: bool) -> bool {
        let changed = self
            .allowed
            .send_if_modified(|now| std::mem::replace(now, allowed) != allowed);
        self.update_watchable();
        if changed {
            match serde_json::to_vec(&Setting { allowed }) {
                Ok(bytes) => self.saver.save(bytes),
                Err(error) => tracing::warn!(%error, "could not save whether the screen is shared"),
            }
        }
        changed
    }

    fn update_watchable(&self) {
        let watchable = *self.allowed.borrow() || self.virtual_screen.load(Ordering::Relaxed);
        self.watchable
            .send_if_modified(|now| std::mem::replace(now, watchable) != watchable);
    }

    fn stop(&self) {
        if self.set(false)
            && let Some(screens) = self.screens.clone()
        {
            tokio::spawn(screens.stop());
        }
    }
}

#[cfg(target_os = "macos")]
const VOUCH_LIFE: std::time::Duration = std::time::Duration::from_mins(1);

#[cfg(target_os = "macos")]
pub fn vouch() -> std::io::Result<String> {
    ::screen::handover::vouch(VOUCH_LIFE)
}

pub(crate) fn question(account: &str, server: Option<&str>) -> screen::Question {
    let language = crate::text::language();
    let detail = server.map_or_else(
        || text!("Kodosi asks once for each account."),
        |server| {
            text!(
                "This account is from {server}. Kodosi asks once for each account.",
                server = server
            )
        },
    );
    screen::Question {
        message: text!(
            "Let the devices of {account} see and control this Mac?",
            account = account
        )
        .in_language(language),
        detail: detail.in_language(language),
        allow: text!("Allow").in_language(language),
        refuse: text!("Don't Allow").in_language(language),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sharing {
    Display,
    Virtual,
}

#[cfg(target_os = "linux")]
async fn desktop_shares() -> Option<Sharing> {
    static PORTAL_SHARES: AtomicBool = AtomicBool::new(false);
    let desktop = match tokio::task::spawn_blocking(::screen::Screen::find)
        .await
        .ok()
        .flatten()?
    {
        ::screen::Screen::Virtual(_) => return Some(Sharing::Virtual),
        ::screen::Screen::Display(desktop) => desktop,
    };
    if desktop.on_x11() || PORTAL_SHARES.load(Ordering::Relaxed) {
        return Some(Sharing::Display);
    }
    let shares = tokio::task::spawn_blocking(kodosi_os::screen::portal_shares)
        .await
        .unwrap_or(false);
    PORTAL_SHARES.store(shares, Ordering::Relaxed);
    shares.then_some(Sharing::Display)
}

#[cfg(not(target_os = "linux"))]
fn desktop_shares() -> std::future::Ready<Option<Sharing>> {
    std::future::ready(Some(Sharing::Display))
}

#[cfg(target_os = "linux")]
const DESKTOP_CHECK: std::time::Duration = std::time::Duration::from_mins(1);

#[cfg(target_os = "linux")]
async fn watch_desktop(host: Weak<Shared>) {
    while let Some(shared) = host.upgrade() {
        ScreenHost(shared).available().await;
        tokio::time::sleep(DESKTOP_CHECK).await;
    }
}

#[cfg(not(target_os = "linux"))]
async fn watch_desktop(host: Weak<Shared>) {
    if let Some(shared) = host.upgrade() {
        ScreenHost(shared).available().await;
    }
}

fn cannot_share() -> Text {
    text!("This computer cannot share its screen.")
}

fn off() -> Text {
    text!(
        "Screen sharing is off on this computer. The person at it can turn it on in Kodosi's settings there."
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use tokio::sync::watch;

    use super::{Shared, Sharing};
    use crate::runtime::saver::Saver;

    #[tokio::test]
    async fn devices_watch_a_virtual_screen_at_once_and_a_display_only_once_it_is_shared() {
        let folder = tempfile::tempdir().unwrap();
        let shared = Shared {
            allowed: watch::channel(false).0,
            available: watch::channel(false).0,
            virtual_screen: AtomicBool::new(false),
            watchable: watch::channel(false).0,
            saver: Saver::file(
                folder.path().join("screen.json"),
                "whether the screen is shared",
            ),
            screens: None,
        };
        let watchable = shared.watchable.subscribe();
        assert!(shared.found(Some(Sharing::Display)));
        assert!(!*watchable.borrow());
        shared.found(Some(Sharing::Virtual));
        assert!(
            *watchable.borrow(),
            "nobody sits at a virtual screen to share it"
        );
        shared.found(Some(Sharing::Display));
        assert!(
            !*watchable.borrow(),
            "the display that the account got since needs the person at the computer"
        );
        shared.set(true);
        assert!(*watchable.borrow());
    }
}
