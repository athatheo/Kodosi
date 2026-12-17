use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use futures_util::StreamExt as _;
use screen::link::Away;
use tokio::{sync::mpsc, task::JoinSet, time::timeout};
use zbus::{OwnedObjectPath, Proxy, connection::Builder};

use super::{FIRST_LOOK, Told, connect};

const LOGIN: &str = "org.freedesktop.login1";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const AUTO_SESSION: &str = "/org/freedesktop/login1/session/auto";
const DESKTOP_SESSION: &str = "XDG_SESSION_ID";
const LOGIN_MANAGER: &str = "org.freedesktop.login1.Manager";
const LOGIN_SESSION: &str = "org.freedesktop.login1.Session";
const RETRY: Duration = Duration::from_secs(10);
const SCREEN_SAVERS: [(&str, &str); 5] = [
    (
        "org.freedesktop.ScreenSaver",
        "/org/freedesktop/ScreenSaver",
    ),
    ("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"),
    ("org.cinnamon.ScreenSaver", "/org/cinnamon/ScreenSaver"),
    ("org.mate.ScreenSaver", "/org/mate/ScreenSaver"),
    ("org.xfce.ScreenSaver", "/org/xfce/ScreenSaver"),
];

#[derive(Default)]
struct Seen {
    login: bool,
    inactive: bool,
    locked: bool,
    savers: [bool; SCREEN_SAVERS.len()],
    listening: [Option<Proxy<'static>>; SCREEN_SAVERS.len()],
}

impl Seen {
    fn away(&self) -> Option<Away> {
        if self.inactive {
            Some(Away::AnotherAccount)
        } else if self.locked
            || self.savers.contains(&true)
            || !self.login && self.listening.iter().all(Option::is_none)
        {
            Some(Away::Locked)
        } else {
            None
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Presence(Arc<Mutex<Seen>>);

impl Presence {
    pub(super) fn away(&self) -> Option<Away> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).away()
    }

    fn note<E: Told>(&self, events: &mpsc::UnboundedSender<E>, change: impl FnOnce(&mut Seen)) {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let before = seen.away();
        change(&mut seen);
        if seen.away() != before {
            drop(events.send(E::changed()));
        }
    }
}

#[derive(Default)]
pub(super) struct Watch {
    pub(super) presence: Presence,
    tasks: JoinSet<()>,
}

impl Watch {
    pub(super) async fn start<E: Told>(
        events: mpsc::UnboundedSender<E>,
        presence: Presence,
    ) -> Self {
        let mut watch = Self {
            presence,
            ..Self::default()
        };
        // Each source retries independently. A missing service must not delay an
        // existing listener or clear its last known lock when the bus restarts.
        let (ready, mut started) = mpsc::channel::<()>(1);
        for source in std::iter::once(None).chain((0..SCREEN_SAVERS.len()).map(Some)) {
            let mut ready = Some(ready.clone());
            let presence = watch.presence.clone();
            let events = events.clone();
            watch.tasks.spawn(async move {
                loop {
                    let listener = timeout(FIRST_LOOK, listen(source, &presence, &events)).await;
                    drop(ready.take());
                    if let Ok(Some(follow)) = listener {
                        follow.await;
                        presence.note(&events, |seen| match source {
                            None => seen.login = false,
                            Some(index) => seen.listening[index] = None,
                        });
                    }
                    tokio::time::sleep(RETRY).await;
                }
            });
        }
        drop(ready);
        let _ = started.recv().await;
        watch
    }

    pub(super) fn wake(&self) {
        let seen = self
            .presence
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for saver in seen.listening.iter().flatten().cloned() {
            tokio::spawn(async move { drop(saver.call_method("SimulateUserActivity", &()).await) });
        }
    }

    pub(super) fn away(&self) -> Option<Away> {
        self.presence.away()
    }
}

async fn login_session() -> Option<Proxy<'static>> {
    let system = connect(Builder::system()).await?;
    let manager = Proxy::new(&system, LOGIN, LOGIN_PATH, LOGIN_MANAGER)
        .await
        .ok()?;
    let named = std::env::var(DESKTOP_SESSION).ok();
    let path = if let Some(path) = session_path(&manager, named).await {
        path
    } else {
        let auto = Proxy::new(&system, LOGIN, AUTO_SESSION, LOGIN_SESSION)
            .await
            .ok()?;
        session_path(&manager, auto.get_property::<String>("Id").await.ok()).await?
    };
    Proxy::new(&system, LOGIN, path, LOGIN_SESSION).await.ok()
}

async fn session_path(manager: &Proxy<'_>, id: Option<String>) -> Option<OwnedObjectPath> {
    manager.call("GetSession", &(id?,)).await.ok()
}

enum Changes {
    Saver(usize, zbus::proxy::SignalStream<'static>),
    Login(
        zbus::proxy::PropertyStream<'static, bool>,
        zbus::proxy::PropertyStream<'static, bool>,
    ),
}

async fn listen<E: Told>(
    source: Option<usize>,
    presence: &Presence,
    events: &mpsc::UnboundedSender<E>,
) -> Option<impl Future<Output = ()>> {
    let proxy = if let Some(index) = source {
        let bus = connect(Builder::session()).await?;
        let (name, path) = SCREEN_SAVERS[index];
        Proxy::new(&bus, name, path, name).await.ok()?
    } else {
        login_session().await?
    };
    let mut owners = proxy.receive_owner_changed().await.ok()?;
    let changes = if let Some(index) = source {
        let changes = proxy.receive_signal("ActiveChanged").await.ok()?;
        let active = proxy.call::<_, _, bool>("GetActive", &()).await.ok()?;
        presence.note(events, |seen| {
            seen.savers[index] = active;
            seen.listening[index] = Some(proxy.clone());
        });
        Changes::Saver(index, changes)
    } else {
        let active = proxy.receive_property_changed::<bool>("Active").await;
        let locked = proxy.receive_property_changed::<bool>("LockedHint").await;
        let (current, hint) = tokio::join!(
            proxy.get_property::<bool>("Active"),
            proxy.get_property::<bool>("LockedHint"),
        );
        presence.note(events, |seen| {
            seen.inactive = !current.as_ref().copied().unwrap_or(false);
            seen.locked = hint.as_ref().copied().unwrap_or(true);
            seen.login = current.is_ok() && hint.is_ok();
        });
        current.ok()?;
        hint.ok()?;
        Changes::Login(active, locked)
    };
    Some(async move {
        let follow = async {
            match changes {
                Changes::Saver(index, mut changes) => {
                    while let Some(change) = changes.next().await {
                        let Ok(active) = change.body().deserialize::<bool>() else {
                            break;
                        };
                        presence.note(events, |seen| seen.savers[index] = active);
                    }
                }
                Changes::Login(mut active, mut locked) => loop {
                    tokio::select! {
                        change = active.next() => {
                            let Some(change) = change else { break };
                            let Ok(active) = change.get().await else { break };
                            presence.note(events, |seen| seen.inactive = !active);
                        }
                        change = locked.next() => {
                            let Some(change) = change else { break };
                            let Ok(locked) = change.get().await else { break };
                            presence.note(events, |seen| seen.locked = locked);
                        }
                    }
                },
            }
        };
        tokio::select! {
            () = follow => {}
            _ = owners.next() => {}
            () = proxy.connection().closed() => {}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_desktop_lock_observer_is_not_evidence_of_an_unlocked_desktop() {
        assert_eq!(Watch::default().away(), Some(Away::Locked));
    }

    #[test]
    fn each_lock_source_must_clear_before_the_desktop_is_available() {
        let mut seen = Seen {
            login: true,
            ..Seen::default()
        };
        seen.savers.fill(true);
        seen.savers[0] = false;
        assert_eq!(seen.away(), Some(Away::Locked));
        seen.inactive = true;
        seen.locked = true;
        seen.savers.fill(false);
        assert_eq!(seen.away(), Some(Away::AnotherAccount));
        seen.inactive = false;
        assert_eq!(seen.away(), Some(Away::Locked));
        seen.locked = false;
        assert_eq!(seen.away(), None);
        seen.login = false;
        assert_eq!(seen.away(), Some(Away::Locked));
    }
}
