use std::{
    collections::HashMap,
    num::NonZeroUsize,
    os::{fd::OwnedFd, unix::fs::OpenOptionsExt as _},
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::time::Instant;
use zbus::{
    Connection, DeserializeDict, DynamicType, MatchRule, MessageStream, ObjectPath,
    OwnedObjectPath, OwnedVariant, Type, Variant, message::Type as MessageType, names::BusName,
};

pub(super) const DESKTOP: &str = "org.freedesktop.portal.Desktop";
pub(super) const DESKTOP_PATH: &str = "/org/freedesktop/portal/desktop";
const REGISTRY: &str = "org.freedesktop.host.portal.Registry";
const REMOTE_DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
const SCREEN_CAST: &str = "org.freedesktop.portal.ScreenCast";
pub(super) const CLIPBOARD: &str = "org.freedesktop.portal.Clipboard";
const INHIBIT: &str = "org.freedesktop.portal.Inhibit";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const PERMISSION_STORE: &str = "org.freedesktop.impl.portal.PermissionStore";
const PERMISSION_STORE_PATH: &str = "/org/freedesktop/impl/portal/PermissionStore";
const KDE_BACKEND: &str = "org.freedesktop.impl.portal.desktop.kde";
const APP_ID: &str = "com.kodosi.Kodosi";
const KEYBOARD: u32 = 1;
const POINTER: u32 = 2;
const MONITOR: u32 = 1;
const CURSOR_EMBEDDED: u32 = 2;
const CURSOR_METADATA: u32 = 4;
const PERSIST: u32 = 2;
const IDLE: u32 = 8;
pub(super) const CALL_LIMIT: Duration = Duration::from_secs(10);

static HANDLES: AtomicU32 = AtomicU32::new(1);

#[derive(Debug)]
pub(super) enum Problem {
    Declined,
    Failed(String),
}

impl From<zbus::Error> for Problem {
    fn from(error: zbus::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

#[derive(Clone)]
pub(super) struct Portal {
    bus: Connection,
    app: Option<&'static str>,
    kde: bool,
}

impl Portal {
    pub(super) async fn connect() -> Option<Self> {
        let bus = zbus::connection::Builder::session()
            .method_timeout(CALL_LIMIT)
            .build()
            .await
            .ok()?;
        let registered = bus
            .call_method(
                Some(DESKTOP),
                DESKTOP_PATH,
                Some(REGISTRY),
                "Register",
                &(APP_ID, options()),
            )
            .await
            .is_ok();
        let kde = on_kde(&bus).await;
        Some(Self {
            bus,
            app: registered.then_some(APP_ID),
            kde,
        })
    }

    pub(super) async fn preauthorized(&self) -> bool {
        let Some(app) = self.app.filter(|_| self.kde) else {
            return false;
        };
        let Ok(reply) = self
            .bus
            .call_method(
                Some(PERMISSION_STORE),
                PERMISSION_STORE_PATH,
                Some(PERMISSION_STORE),
                "Lookup",
                &("kde-authorized", "remote-desktop"),
            )
            .await
        else {
            return false;
        };
        reply
            .body()
            .deserialize::<(HashMap<String, Vec<String>>, OwnedVariant)>()
            .is_ok_and(|(apps, _)| {
                apps.get(app)
                    .is_some_and(|granted| granted.iter().any(|grant| grant == "yes"))
            })
    }

    pub(super) async fn preauthorize(&self) -> bool {
        let Some(app) = self.app.filter(|_| self.kde) else {
            return false;
        };
        self.bus
            .call_method(
                Some(PERMISSION_STORE),
                PERMISSION_STORE_PATH,
                Some(PERMISSION_STORE),
                "SetPermission",
                &("kde-authorized", true, "remote-desktop", app, vec!["yes"]),
            )
            .await
            .is_ok()
    }

    pub(super) async fn start(
        &self,
        restore: Option<String>,
        limit: Duration,
    ) -> Result<Desktop, Problem> {
        let deadline = Instant::now() + limit;
        let created: Created = self
            .request(REMOTE_DESKTOP, "CreateSession", deadline, |token| {
                (with_handle(
                    token,
                    [("session_handle_token", handle().into())],
                ),)
            })
            .await?;
        let session = created
            .session_handle
            .and_then(|path| OwnedObjectPath::try_from(path).ok())
            .ok_or_else(|| Problem::Failed("the portal made no session".to_owned()))?;
        match self.share(&session, restore, deadline).await {
            Ok(started) => Ok(Desktop {
                bus: self.bus.clone(),
                displays: displays(&started),
                token: started.restore_token,
                input: started.devices.unwrap_or_default() & (KEYBOARD | POINTER) != 0,
                clipboard: started.clipboard_enabled.unwrap_or_default(),
                session,
            }),
            Err(problem) => {
                close(&self.bus, &session).await;
                Err(problem)
            }
        }
    }

    async fn share(
        &self,
        session: &ObjectPath<'_>,
        restore: Option<String>,
        deadline: Instant,
    ) -> Result<Started, Problem> {
        drop(
            self.bus
                .call_method(
                    Some(DESKTOP),
                    DESKTOP_PATH,
                    Some(CLIPBOARD),
                    "RequestClipboard",
                    &(session, options()),
                )
                .await,
        );
        let mut devices = vec![
            ("types", Variant::from(KEYBOARD | POINTER)),
            ("persist_mode", Variant::from(PERSIST)),
        ];
        if let Some(restore) = restore {
            devices.push(("restore_token", Variant::from(restore)));
        }
        let _: Answer = self
            .request(REMOTE_DESKTOP, "SelectDevices", deadline, |token| {
                (session, with_handle(token, devices))
            })
            .await?;
        let cursor = if self.cursor_modes().await & CURSOR_METADATA == 0 {
            CURSOR_EMBEDDED
        } else {
            CURSOR_METADATA
        };
        let _: Answer = self
            .request(SCREEN_CAST, "SelectSources", deadline, |token| {
                (
                    session,
                    with_handle(
                        token,
                        [
                            ("types", Variant::from(MONITOR)),
                            ("multiple", Variant::from(true)),
                            ("cursor_mode", Variant::from(cursor)),
                        ],
                    ),
                )
            })
            .await?;
        self.request(REMOTE_DESKTOP, "Start", deadline, |token| {
            (session, "", with_handle(token, []))
        })
        .await
    }

    async fn cursor_modes(&self) -> u32 {
        let Ok(reply) = self
            .bus
            .call_method(
                Some(DESKTOP),
                DESKTOP_PATH,
                Some(PROPERTIES),
                "Get",
                &(SCREEN_CAST, "AvailableCursorModes"),
            )
            .await
        else {
            return 0;
        };
        reply
            .body()
            .deserialize::<OwnedVariant>()
            .ok()
            .and_then(|modes| u32::try_from(modes).ok())
            .unwrap_or_default()
    }

    pub(super) async fn inhibit(&self) -> Option<OwnedObjectPath> {
        let reply = self
            .bus
            .call_method(
                Some(DESKTOP),
                DESKTOP_PATH,
                Some(INHIBIT),
                "Inhibit",
                &("", IDLE, with_handle(&handle(), [])),
            )
            .await
            .ok()?;
        reply.body().deserialize::<OwnedObjectPath>().ok()
    }

    pub(super) async fn uninhibit(&self, request: &ObjectPath<'_>) {
        drop(
            self.bus
                .call_method(Some(DESKTOP), request, Some(REQUEST), "Close", &())
                .await,
        );
    }

    async fn request<B, T>(
        &self,
        interface: &'static str,
        method: &'static str,
        deadline: Instant,
        body: impl FnOnce(&str) -> B + Send,
    ) -> Result<T, Problem>
    where
        B: Serialize + DynamicType + Send + Sync,
        T: DeserializeOwned + Type + Send,
    {
        let token = handle();
        let sender = self.bus.unique_name().map_or_else(String::new, |name| {
            name.trim_start_matches(':').replace('.', "_")
        });
        let path = format!("{DESKTOP_PATH}/request/{sender}/{token}");
        let rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(REQUEST)
            .member("Response")
            .path(path.as_str())
            .build()?;
        let mut answers =
            MessageStream::for_match_rule(rule, &self.bus, Some(NonZeroUsize::MIN)).await?;
        self.bus
            .call_method(
                Some(DESKTOP),
                DESKTOP_PATH,
                Some(interface),
                method,
                &body(&token),
            )
            .await?;
        let Ok(answer) = tokio::time::timeout_at(deadline, answers.next()).await else {
            drop(
                self.bus
                    .call_method(Some(DESKTOP), path.as_str(), Some(REQUEST), "Close", &())
                    .await,
            );
            return Err(Problem::Declined);
        };
        let answer =
            answer.ok_or_else(|| Problem::Failed("the portal did not answer".to_owned()))??;
        let (code, results) = answer.body().deserialize::<(u32, T)>()?;
        match code {
            0 => Ok(results),
            1 => Err(Problem::Declined),
            _ => Err(Problem::Failed(format!(
                "the portal could not {method}: {code}"
            ))),
        }
    }
}

pub(super) struct Desktop {
    bus: Connection,
    session: OwnedObjectPath,
    pub(super) displays: Vec<Shared>,
    pub(super) token: Option<String>,
    pub(super) input: bool,
    pub(super) clipboard: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shared {
    pub(super) node: u32,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
}

impl Desktop {
    pub(super) fn session(&self) -> &ObjectPath<'_> {
        &self.session
    }

    pub(super) fn bus(&self) -> &Connection {
        &self.bus
    }

    pub(super) async fn pipewire(&self) -> Result<OwnedFd, Problem> {
        let reply = self
            .bus
            .call_method(
                Some(DESKTOP),
                DESKTOP_PATH,
                Some(SCREEN_CAST),
                "OpenPipeWireRemote",
                &(&self.session, options()),
            )
            .await?;
        Ok(reply.body().deserialize::<zbus::OwnedFd>()?.into())
    }

    pub(super) async fn eis(&self) -> Result<OwnedFd, Problem> {
        let reply = self
            .bus
            .call_method(
                Some(DESKTOP),
                DESKTOP_PATH,
                Some(REMOTE_DESKTOP),
                "ConnectToEIS",
                &(&self.session, options()),
            )
            .await?;
        Ok(reply.body().deserialize::<zbus::OwnedFd>()?.into())
    }

    pub(super) async fn closing(&self) -> Result<MessageStream, Problem> {
        let rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(SESSION)
            .member("Closed")
            .path(self.session.as_ref())
            .build()?;
        Ok(MessageStream::for_match_rule(rule, &self.bus, Some(NonZeroUsize::MIN)).await?)
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let (bus, session) = (self.bus.clone(), self.session.clone());
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move { close(&bus, &session).await });
        }
    }
}

async fn on_kde(bus: &Connection) -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if desktop
        .split(':')
        .any(|name| name.eq_ignore_ascii_case("KDE"))
    {
        return true;
    }
    let (Ok(bus), Ok(backend)) = (
        zbus::fdo::DBusProxy::new(bus).await,
        BusName::try_from(KDE_BACKEND),
    ) else {
        return false;
    };
    bus.name_has_owner(backend).await.unwrap_or(false)
}

async fn close(bus: &Connection, session: &ObjectPath<'_>) {
    drop(
        bus.call_method(Some(DESKTOP), session, Some(SESSION), "Close", &())
            .await,
    );
}

#[derive(Debug, Default, DeserializeDict, Type)]
#[zbus(signature = "a{sv}")]
struct Created {
    session_handle: Option<String>,
}

#[derive(Debug, Default, DeserializeDict, Type)]
#[zbus(signature = "a{sv}")]
struct Answer {}

#[derive(Debug, Default, DeserializeDict, Type)]
#[zbus(signature = "a{sv}")]
struct Started {
    devices: Option<u32>,
    clipboard_enabled: Option<bool>,
    restore_token: Option<String>,
    streams: Option<Vec<(u32, Stream)>>,
}

#[derive(Debug, Default, DeserializeDict, Type)]
#[zbus(signature = "a{sv}")]
struct Stream {
    position: Option<(i32, i32)>,
    size: Option<(i32, i32)>,
}

fn displays(started: &Started) -> Vec<Shared> {
    started
        .streams
        .iter()
        .flatten()
        .filter_map(|(node, stream)| {
            let (x, y) = stream.position.unwrap_or_default();
            let (width, height) = stream.size?;
            Some(Shared {
                node: *node,
                x: f64::from(x),
                y: f64::from(y),
                width: f64::from(width),
                height: f64::from(height),
            })
        })
        .collect()
}

fn handle() -> String {
    format!(
        "kodosi{}x{}",
        std::process::id(),
        HANDLES.fetch_add(1, Ordering::Relaxed)
    )
}

fn options() -> HashMap<&'static str, Variant<'static>> {
    HashMap::new()
}

fn with_handle<'v>(
    token: &str,
    entries: impl IntoIterator<Item = (&'static str, Variant<'v>)>,
) -> HashMap<&'static str, Variant<'v>> {
    let mut options: HashMap<&'static str, Variant<'v>> = entries.into_iter().collect();
    options.insert("handle_token", Variant::from(token.to_owned()));
    options
}

pub(super) struct Grant {
    path: PathBuf,
    kept: Option<Kept>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    token: String,
    input: bool,
}

impl Grant {
    pub(super) fn read(path: PathBuf) -> Self {
        let kept = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self { path, kept }
    }

    pub(super) fn token(&self) -> Option<String> {
        self.kept.as_ref().map(|kept| kept.token.clone())
    }

    pub(super) fn input(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.input)
    }

    pub(super) async fn keep(&mut self, token: Option<String>, input: bool) {
        self.kept = token.map(|token| Kept { token, input });
        let path = self.path.clone();
        let kept = self.kept.clone();
        drop(tokio::task::spawn_blocking(move || write(&path, kept.as_ref())).await);
    }

    pub(super) async fn forget(&mut self) {
        self.keep(None, false).await;
    }
}

fn write(path: &std::path::Path, kept: Option<&Kept>) {
    let Some(kept) = kept else {
        drop(std::fs::remove_file(path));
        return;
    };
    let (Some(folder), Ok(bytes)) = (path.parent(), serde_json::to_vec(kept)) else {
        return;
    };
    let fresh = path.with_extension("new");
    let written = std::fs::create_dir_all(folder).and_then(|()| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&fresh)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        file.sync_all()
    });
    if written.is_ok() {
        drop(std::fs::rename(&fresh, path));
    }
}
