//! This computer's screen on a terminal's canvas, which its owner's devices watch and control
//! once the person at the computer allowed it here, or at once on a virtual screen, which nobody
//! sits at. Kodosi Screen, a helper program of Kodosi's, does the capture, so that macOS grants
//! Screen Recording and Accessibility to it alone and the desktop's portal on Linux asks in
//! Kodosi's name. On Linux, an X11 desktop, a desktop whose portal shares the screen and takes
//! input, or an installed desktop on a virtual screen while the account has no display offers the
//! sharing.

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

/// Whether the person at the computer lets its owner's other devices watch its screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Setting {
    allowed: bool,
}

#[derive(Clone)]
pub(crate) struct ScreenHost(Arc<Shared>);

struct Shared {
    allowed: watch::Sender<bool>,
    /// Whether this computer can share its screen, as the last check found.
    available: watch::Sender<bool>,
    /// The last check found no display of the account, but a desktop that Kodosi starts on a
    /// virtual screen, which nobody sits at.
    virtual_screen: AtomicBool,
    /// Whether the owner's devices may watch the screen now: the person at the computer turned the
    /// sharing on, or the screen is a virtual one.
    watchable: watch::Sender<bool>,
    saver: Saver,
    /// `None` where Kodosi Screen did not come with the app.
    screens: Option<Screens>,
}

impl ScreenHost {
    /// `owner` names the account that owns the host, which Kodosi Screen serves on a Mac only
    /// once the person at it allowed that account.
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

    /// Whether Kodosi Screen came with the app and the computer has a screen for it to share.
    pub(crate) async fn available(&self) -> bool {
        let sharing = if self.0.screens.is_some() {
            desktop_shares().await
        } else {
            None
        };
        self.0.found(sharing)
    }

    /// Whether this computer can share its screen, as the last check found. Its owner's other
    /// devices offer the screen only then, so a server without a desktop never offers it.
    pub(crate) fn availability(&self) -> watch::Receiver<bool> {
        self.0.available.subscribe()
    }

    pub(crate) fn allowed(&self) -> watch::Receiver<bool> {
        self.0.allowed.subscribe()
    }

    pub(crate) fn watchable(&self) -> watch::Receiver<bool> {
        self.0.watchable.subscribe()
    }

    /// Whether the person at the computer turns the sharing of its display on here: Kodosi Screen
    /// came with the app and the account has a display that it can share. A desktop on a virtual
    /// screen needs no switch, as nobody sits at it.
    pub(crate) async fn shares_a_display(&self) -> bool {
        self.available().await && !self.0.virtual_screen.load(Ordering::Relaxed)
    }

    /// The person at the computer turns the sharing on there. Kodosi Screen asks them first
    /// whether the devices of this account may see and control the computer, unless they allowed
    /// it before, and on a Mac only with the `vouch` of the app for their click. The command waits
    /// for their answer. Then it is the time for the system to ask them for what Kodosi Screen may
    /// not do yet.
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

    /// The person at the computer turns the sharing off there, which also takes back every
    /// account that they allowed in Kodosi Screen.
    pub(crate) fn turn_off(&self) {
        self.0.set(false);
        if let Some(screens) = self.0.screens.clone() {
            tokio::spawn(screens.forget());
        }
    }

    /// What Kodosi Screen may do with the display, while the sharing is on.
    pub(crate) async fn access(&self) -> Option<ScreenAccess> {
        if !self.shares_a_display().await {
            return None;
        }
        self.screens().await.ok()?.access().await
    }

    /// Whether a desktop runs on a virtual screen, whose apps would close with Kodosi.
    pub(crate) fn keeps_a_desktop(&self) -> bool {
        self.0
            .screens
            .as_ref()
            .is_some_and(Screens::keeps_a_desktop)
    }

    /// Refuses where Kodosi Screen did not come with the app or the desktop does not let it share
    /// the screen, so the screen never shows.
    pub(crate) async fn offered(&self) -> Result<(), Text> {
        if self.available().await {
            Ok(())
        } else {
            Err(cannot_share())
        }
    }

    /// Refuses unless the person at the computer allowed the sharing, which a virtual screen does
    /// not need.
    async fn check(&self) -> Result<(), Text> {
        self.offered().await?;
        if *self.0.watchable.borrow() {
            Ok(())
        } else {
            Err(off())
        }
    }

    pub(crate) async fn watch(&self, viewer: Viewer) -> Result<PipeEnds, Text> {
        self.screens().await?.watch(viewer).await
    }

    pub(crate) async fn show(&self, shown: ScreenShown) -> Result<(), Text> {
        self.screens().await?.show(shown).await;
        Ok(())
    }

    /// Ends every view of the screen, so Kodosi Screen quits, and waits for the setting to be saved.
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
    /// As if the check of the desktop found whether this computer can share its display.
    pub(crate) fn found(&self, available: bool) {
        self.0.found(available.then_some(Sharing::Display));
    }
}

impl Shared {
    /// Keeps what the check of the desktop found, and returns whether this computer can share a
    /// screen.
    fn found(&self, sharing: Option<Sharing>) -> bool {
        self.virtual_screen
            .store(sharing == Some(Sharing::Virtual), Ordering::Relaxed);
        let available = sharing.is_some();
        self.available
            .send_if_modified(|now| std::mem::replace(now, available) != available);
        self.update_watchable();
        available
    }

    /// Returns whether the setting changed.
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

    /// The sharing ended at the computer: the person stopped it in Kodosi Screen, or Kodosi
    /// Screen does not serve this account. Every view of the screen ends.
    fn stop(&self) {
        if self.set(false)
            && let Some(screens) = self.screens.clone()
        {
            tokio::spawn(screens.stop());
        }
    }
}

/// How long Kodosi's app vouches for a click, which may wait for Kodosi Screen to start.
#[cfg(target_os = "macos")]
const VOUCH_LIFE: std::time::Duration = std::time::Duration::from_mins(1);

/// Kodosi's app vouches that the person at this Mac just clicked its switch to share the screen.
///
/// Kodosi Screen asks them only with the vouch. Only the code that runs on that click calls this,
/// through the C contract, and sends what it returns with `screen.allow`; no host makes an offer.
#[cfg(target_os = "macos")]
pub fn vouch() -> std::io::Result<String> {
    ::screen::handover::vouch(VOUCH_LIFE)
}

/// What Kodosi Screen asks the person at the Mac before the devices of `account` see it. An
/// account of another server than Kodosi's says which, as anyone can run one with any names.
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

/// What Kodosi Screen shares on this computer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sharing {
    /// The account's own display, which someone can sit at.
    Display,
    /// The account's desktop on a virtual screen that Kodosi starts, while it has no display.
    Virtual,
}

/// What Kodosi Screen can share on this Linux computer: the account's display, where the X server
/// shares an X11 desktop and the desktop's portal one on Wayland, which may lack what Kodosi Screen
/// needs, else a desktop on a virtual screen. A server has neither. A portal that shared it once
/// keeps doing so.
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

/// A Mac and Windows let Kodosi Screen share the display, with what they grant it.
#[cfg(not(target_os = "linux"))]
fn desktop_shares() -> std::future::Ready<Option<Sharing>> {
    std::future::ready(Some(Sharing::Display))
}

/// How often Kodosi checks again whether the desktop lets Kodosi Screen share it.
#[cfg(target_os = "linux")]
const DESKTOP_CHECK: std::time::Duration = std::time::Duration::from_mins(1);

/// Checks whether the desktop lets Kodosi Screen share it, and again each minute: the person can
/// sign in to the desktop after Kodosi started, or end it while Kodosi runs.
#[cfg(target_os = "linux")]
async fn watch_desktop(host: Weak<Shared>) {
    while let Some(shared) = host.upgrade() {
        ScreenHost(shared).available().await;
        tokio::time::sleep(DESKTOP_CHECK).await;
    }
}

/// A Mac and Windows keep their desktop while Kodosi runs.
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
