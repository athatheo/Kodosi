use std::sync::{Arc, Mutex, PoisonError};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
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
const SCREEN_SAVERS: [(&str, &str); 2] = [
    (
        "org.freedesktop.ScreenSaver",
        "/org/freedesktop/ScreenSaver",
    ),
    ("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"),
];

#[derive(Debug, Default, Clone, Copy)]
struct Seen {
    inactive: bool,
    locked: bool,
    savers: [bool; SCREEN_SAVERS.len()],
}

#[derive(Default)]
pub(super) struct Watch {
    seen: Arc<Mutex<Seen>>,
    savers: Vec<Proxy<'static>>,
    tasks: JoinSet<()>,
}

impl Watch {
    pub(super) async fn start<E: Told>(events: mpsc::UnboundedSender<E>) -> Self {
        let mut watch = Self::default();
        let seen = Arc::clone(&watch.seen);
        let login_events = events.clone();
        let login = async {
            let session = login_session().await?;
            let active = session.receive_property_changed::<bool>("Active").await;
            let locked = session.receive_property_changed::<bool>("LockedHint").await;
            let (current, hint) = tokio::join!(
                session.get_property::<bool>("Active"),
                session.get_property::<bool>("LockedHint"),
            );
            note(&seen, |seen| {
                seen.inactive = current.is_ok_and(|value| !value);
                seen.locked = hint.unwrap_or_default();
            });
            Some(follow_login(active, locked, seen, login_events))
        };
        // A slow desktop service must not discard the lock state that another
        // one has already reported, or leave its listener running unattached.
        let (login, _) = tokio::join!(
            timeout(FIRST_LOOK, login),
            timeout(FIRST_LOOK, watch.listen_to_savers(events)),
        );
        if let Ok(Some(task)) = login {
            watch.tasks.spawn(task);
        }
        watch
    }

    async fn listen_to_savers<E: Told>(&mut self, events: mpsc::UnboundedSender<E>) {
        let Some(bus) = connect(Builder::session()).await else {
            return;
        };
        let mut pending = SCREEN_SAVERS
            .into_iter()
            .enumerate()
            .map(async |(index, (name, path))| {
                let saver = Proxy::new(&bus, name, path, name).await.ok()?;
                let changes = saver.receive_signal("ActiveChanged").await.ok()?;
                let active = saver.call::<_, _, bool>("GetActive", &()).await.ok()?;
                Some((index, saver, changes, active))
            })
            .collect::<FuturesUnordered<_>>();
        while let Some(result) = pending.next().await {
            let Some((index, saver, changes, active)) = result else {
                continue;
            };
            note(&self.seen, |seen| seen.savers[index] = active);
            self.tasks.spawn(follow_saver(
                changes,
                index,
                Arc::clone(&self.seen),
                events.clone(),
            ));
            self.savers.push(saver);
        }
    }

    pub(super) fn wake(&self) {
        for saver in self.savers.clone() {
            tokio::spawn(async move { drop(saver.call_method("SimulateUserActivity", &()).await) });
        }
    }

    pub(super) fn away(&self) -> Option<Away> {
        let seen = *self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.inactive {
            Some(Away::AnotherAccount)
        } else if seen.locked || seen.savers.contains(&true) {
            Some(Away::Locked)
        } else {
            None
        }
    }
}

fn note(seen: &Mutex<Seen>, change: impl FnOnce(&mut Seen)) {
    change(&mut seen.lock().unwrap_or_else(PoisonError::into_inner));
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

async fn follow_login<E: Told>(
    mut active: zbus::proxy::PropertyStream<'static, bool>,
    mut locked: zbus::proxy::PropertyStream<'static, bool>,
    seen: Arc<Mutex<Seen>>,
    events: mpsc::UnboundedSender<E>,
) {
    loop {
        tokio::select! {
            Some(change) = active.next() => {
                if let Ok(active) = change.get().await {
                    note(&seen, |seen| seen.inactive = !active);
                }
            }
            Some(change) = locked.next() => {
                if let Ok(locked) = change.get().await {
                    note(&seen, |seen| seen.locked = locked);
                }
            }
            else => return,
        }
        if events.send(E::changed()).is_err() {
            return;
        }
    }
}

async fn follow_saver<E: Told>(
    mut changes: zbus::proxy::SignalStream<'static>,
    index: usize,
    seen: Arc<Mutex<Seen>>,
    events: mpsc::UnboundedSender<E>,
) {
    while let Some(change) = changes.next().await {
        if let Ok(active) = change.body().deserialize::<bool>() {
            note(&seen, |seen| seen.savers[index] = active);
            if events.send(E::changed()).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_lock_source_must_clear_before_the_desktop_is_available() {
        let watch = Watch::default();
        note(&watch.seen, |seen| seen.savers.fill(true));
        note(&watch.seen, |seen| seen.savers[0] = false);
        assert_eq!(watch.away(), Some(Away::Locked));
        note(&watch.seen, |seen| {
            seen.inactive = true;
            seen.locked = true;
            seen.savers.fill(false);
        });
        assert_eq!(watch.away(), Some(Away::AnotherAccount));
        note(&watch.seen, |seen| seen.inactive = false);
        assert_eq!(watch.away(), Some(Away::Locked));
        note(&watch.seen, |seen| seen.locked = false);
        assert_eq!(watch.away(), None);
    }
}
