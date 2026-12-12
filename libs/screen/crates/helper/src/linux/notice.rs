use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use futures_util::StreamExt as _;
use screen::link::Notice;
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};
use zbus::{
    Connection, ObjectPath, OwnedVariant, Proxy, Type, Variant, object_server::SignalEmitter,
};

use super::{Told, connect};

// Leave the host time to reap the helper within its two-second quit deadline.
const HIDE_LIMIT: Duration = Duration::from_secs(1);
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const STOP_ACTION: &str = "stop";
const ICON: &str = "com.kodosi.Kodosi";
const ROOT: i32 = 0;
const WHO: i32 = 1;
const STOP: i32 = 2;

pub(super) type Unnoticed = Arc<dyn Fn() + Send + Sync>;

pub(super) struct Tray {
    notice: watch::Sender<Option<Notice>>,
    task: JoinHandle<()>,
}

impl Tray {
    pub(super) fn start<E: Told>(
        events: mpsc::UnboundedSender<E>,
        unnoticed: Option<Unnoticed>,
    ) -> Self {
        let stopped: Stopped = Arc::new(move || drop(events.send(E::stopped())));
        let (notice, mut changes) = watch::channel(None);
        let task = tokio::spawn(async move {
            let mut shown: Option<Shown> = None;
            while changes.changed().await.is_ok() {
                let notice = changes.borrow_and_update().clone();
                shown = match (notice, shown) {
                    (Some(notice), Some(shown)) => {
                        shown.update(&notice).await;
                        Some(shown)
                    }
                    (Some(notice), None) => {
                        let shown =
                            Shown::show(&notice, Arc::clone(&stopped), unnoticed.is_some()).await;
                        if shown.is_none()
                            && let Some(unnoticed) = &unnoticed
                        {
                            unnoticed();
                        }
                        shown
                    }
                    (None, shown) => {
                        if let Some(shown) = shown {
                            shown.hide().await;
                        }
                        None
                    }
                };
            }
            if let Some(shown) = shown {
                shown.hide().await;
            }
        });
        Self { notice, task }
    }

    pub(super) fn show(&self, notice: Option<Notice>) {
        self.notice.send_replace(notice);
    }

    pub(super) async fn end(&mut self) {
        self.notice = watch::channel(None).0;
        if tokio::time::timeout(HIDE_LIMIT, &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
            drop((&mut self.task).await);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.task.abort();
    }
}

enum Shown {
    Tray(Connection),
    Notification(Notification),
}

impl Shown {
    async fn show(notice: &Notice, stopped: Stopped, notifies: bool) -> Option<Self> {
        if let Some(tray) = in_tray(notice, Arc::clone(&stopped)).await {
            return Some(Self::Tray(tray));
        }
        if notifies {
            return Notification::show(notice, stopped)
                .await
                .map(Self::Notification);
        }
        None
    }

    async fn update(&self, notice: &Notice) {
        match self {
            Self::Tray(bus) => update_tray(bus, notice).await,
            Self::Notification(notification) => notification.update(notice).await,
        }
    }

    async fn hide(self) {
        if let Self::Notification(notification) = self {
            notification.hide().await;
        }
    }
}

async fn in_tray(notice: &Notice, stopped: Stopped) -> Option<Connection> {
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let tray = zbus::connection::Builder::session()
        .name(name.as_str())
        .serve_at(
            ITEM_PATH,
            Item {
                watching: notice.watching.clone(),
            },
        )
        .serve_at(
            MENU_PATH,
            Menu {
                revision: 1,
                watching: notice.watching.clone(),
                stop: notice.stop.clone(),
                stopped,
            },
        );
    let bus = connect(tray).await?;
    let watcher = Proxy::new(&bus, WATCHER, WATCHER_PATH, WATCHER)
        .await
        .ok()?;
    if !watcher
        .get_property::<bool>("IsStatusNotifierHostRegistered")
        .await
        .unwrap_or_default()
    {
        return None;
    }
    watcher
        .call_method("RegisterStatusNotifierItem", &(name.as_str(),))
        .await
        .ok()?;
    Some(bus)
}

async fn update_tray(bus: &Connection, notice: &Notice) {
    let server = bus.object_server();
    if let Ok(item) = server.interface::<_, Item>(ITEM_PATH).await {
        item.get_mut().await.watching.clone_from(&notice.watching);
        drop(Item::new_title(item.signal_emitter()).await);
        drop(Item::new_tool_tip(item.signal_emitter()).await);
    }
    if let Ok(menu) = server.interface::<_, Menu>(MENU_PATH).await {
        let revision = {
            let mut menu = menu.get_mut().await;
            menu.watching.clone_from(&notice.watching);
            menu.stop.clone_from(&notice.stop);
            menu.revision += 1;
            menu.revision
        };
        drop(Menu::layout_updated(menu.signal_emitter(), revision, ROOT).await);
    }
}

struct Notification {
    notifications: Proxy<'static>,
    id: Arc<AtomicU32>,
    buttons: bool,
    clicks: JoinHandle<()>,
}

impl Drop for Notification {
    fn drop(&mut self) {
        self.clicks.abort();
    }
}

impl Notification {
    async fn show(notice: &Notice, stopped: Stopped) -> Option<Self> {
        let bus = connect(zbus::connection::Builder::session()).await?;
        let notifications = Proxy::new(&bus, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS)
            .await
            .ok()?;
        let buttons = notifications
            .call::<_, _, Vec<String>>("GetCapabilities", &())
            .await
            .ok()?
            .iter()
            .any(|capability| capability == "actions");
        let mut invoked = notifications.receive_signal("ActionInvoked").await.ok()?;
        let id = Arc::new(AtomicU32::new(
            notify(&notifications, notice, 0, buttons).await?,
        ));
        let shown = Arc::clone(&id);
        let clicks = tokio::spawn(async move {
            while let Some(signal) = invoked.next().await {
                if let Ok((clicked, action)) = signal.body().deserialize::<(u32, String)>()
                    && clicked == shown.load(Ordering::Relaxed)
                    && action == STOP_ACTION
                {
                    stopped();
                }
            }
        });
        Some(Self {
            notifications,
            id,
            buttons,
            clicks,
        })
    }

    async fn update(&self, notice: &Notice) {
        let shown = self.id.load(Ordering::Relaxed);
        if let Some(id) = notify(&self.notifications, notice, shown, self.buttons).await {
            self.id.store(id, Ordering::Relaxed);
        }
    }

    async fn hide(self) {
        let id = self.id.swap(0, Ordering::Relaxed);
        drop(
            self.notifications
                .call_method("CloseNotification", &(id,))
                .await,
        );
    }
}

async fn notify(
    notifications: &Proxy<'_>,
    notice: &Notice,
    replaces: u32,
    buttons: bool,
) -> Option<u32> {
    let actions = if buttons {
        vec![STOP_ACTION, notice.stop.as_str()]
    } else {
        Vec::new()
    };
    let hints = HashMap::from([
        ("resident", Variant::from(true)),
        ("desktop-entry", Variant::from(ICON)),
    ]);
    notifications
        .call(
            "Notify",
            &(
                "Kodosi",
                replaces,
                ICON,
                notice.watching.as_str(),
                "",
                actions,
                hints,
                0_i32,
            ),
        )
        .await
        .ok()
}

struct Item {
    watching: String,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "SystemServices"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "kodosi-screen"
    }

    #[zbus(property)]
    fn title(&self) -> String {
        self.watching.clone()
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ICON
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
        (
            ICON.to_owned(),
            Vec::new(),
            self.watching.clone(),
            String::new(),
        )
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    #[zbus(signal)]
    async fn new_title(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

struct Menu {
    revision: u32,
    watching: String,
    stop: String,
    stopped: Stopped,
}

type Stopped = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, serde::Serialize, Type, Variant, OwnedVariant)]
struct Layout {
    id: i32,
    properties: HashMap<String, OwnedVariant>,
    children: Vec<OwnedVariant>,
}

impl Menu {
    fn properties(&self, id: i32, named: &[String]) -> HashMap<String, OwnedVariant> {
        let mut properties = HashMap::new();
        let mut set = |name: &str, value: Variant<'_>| {
            if (named.is_empty() || named.iter().any(|wanted| wanted == name))
                && let Ok(value) = value.try_into_owned()
            {
                properties.insert(name.to_owned(), value);
            }
        };
        match id {
            ROOT => set("children-display", Variant::from("submenu")),
            WHO => {
                set("label", Variant::from(self.watching.as_str()));
                set("enabled", Variant::from(false));
            }
            STOP => set("label", Variant::from(self.stop.as_str())),
            _ => {}
        }
        properties
    }

    fn layout(&self, id: i32, depth: i32, named: &[String]) -> Layout {
        let children = if id == ROOT && depth != 0 {
            [WHO, STOP]
                .into_iter()
                .filter_map(|child| {
                    OwnedVariant::try_from(self.layout(child, depth - 1, named)).ok()
                })
                .collect()
        } else {
            Vec::new()
        };
        Layout {
            id,
            properties: self.properties(id, named),
            children,
        }
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(&self, parent: i32, depth: i32, properties: Vec<String>) -> (u32, Layout) {
        (self.revision, self.layout(parent, depth, &properties))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        properties: Vec<String>,
    ) -> Vec<(i32, HashMap<String, OwnedVariant>)> {
        let ids = if ids.is_empty() {
            vec![ROOT, WHO, STOP]
        } else {
            ids
        };
        ids.into_iter()
            .map(|id| (id, self.properties(id, &properties)))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<OwnedVariant> {
        self.properties(id, &[])
            .remove(name)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs(name.to_owned()))
    }

    fn event(&self, id: i32, event: &str, _data: Variant<'_>, _timestamp: u32) {
        if id == STOP && event == "clicked" {
            (self.stopped)();
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, event, _, _) in &events {
            if *id == STOP && event == "clicked" {
                (self.stopped)();
            }
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_stalled_tray_cannot_outlive_shutdown() {
        let (notice, changes) = watch::channel(None);
        let mut tray = Tray {
            notice,
            task: tokio::spawn(async move {
                std::future::pending::<()>().await;
                drop(changes);
            }),
        };
        let start = tokio::time::Instant::now();
        tray.end().await;
        assert!(tray.task.is_finished());
        assert_eq!(start.elapsed(), HIDE_LIMIT);
    }
}
