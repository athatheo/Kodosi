use std::{
    ffi::OsString,
    fmt,
    fmt::Write as _,
    io,
    path::PathBuf,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use stream::viewer::{self, Viewer};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    process::Command,
    sync::{Mutex, mpsc, oneshot, watch},
};

use crate::{
    link::{self, Access, Away, FromHelper, Message, Notice, VERSION, Window, WindowId},
    live::{Calls, Event, Live, Mailbox, Wanted, WindowViewer},
    wire::ToScreen,
};

const EVENTS: usize = 1024;
const HELLO_LIMIT: Duration = Duration::from_secs(15);
static SEATS: AtomicU64 = AtomicU64::new(1);

pub struct Settings {
    pub helper: PathBuf,
    pub arguments: Vec<OsString>,
    pub notice: Arc<dyn Fn(&[String]) -> Notice + Send + Sync>,
    pub stopped: Arc<dyn Fn() + Send + Sync>,
    pub problem: Arc<dyn Fn(&str) + Send + Sync>,
    pub owner: watch::Receiver<Option<String>>,
}

#[derive(Debug)]
pub enum Error {
    Helper(String),
    Stopped,
    /// One window is under control, so nobody can watch the whole screen.
    Occupied,
    Malformed,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Helper(problem) => write!(formatter, "the screen helper failed: {problem}"),
            Self::Stopped => formatter.write_str("the screen stopped"),
            Self::Occupied => formatter.write_str("one window of the screen is under control"),
            Self::Malformed => formatter.write_str("a message that does not read"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Helper(error.to_string())
    }
}

#[derive(Clone)]
pub struct Screens {
    shared: Arc<Shared>,
}

#[derive(Clone, Default)]
pub struct Catalog {
    pub windows: Vec<Window>,
    pub watchers: Vec<(String, String)>,
    pub access: Access,
    pub away: Option<Away>,
    pub interruption: u64,
    pub physical: u64,
    pub obstructed: bool,
    pub stopped: bool,
    pub last_input: Option<std::time::Instant>,
    pub(crate) listed: u64,
}

#[derive(Clone)]
pub struct Listing {
    events: mpsc::Sender<Event>,
    priority: mpsc::Sender<Event>,
    pub current: watch::Receiver<Catalog>,
    #[cfg(target_os = "linux")]
    pub login: Option<Arc<crate::WindowLogin>>,
}

impl Listing {
    pub fn bind(&self, target: WindowId) -> Binding {
        Binding {
            listing: self.clone(),
            target,
            id: SEATS.fetch_add(1, Ordering::Relaxed),
            operator: None,
        }
    }
}

#[derive(Clone)]
pub struct Binding {
    pub listing: Listing,
    pub target: WindowId,
    id: u64,
    operator: Option<String>,
}

impl Binding {
    /// Keep the host's stop notice visible even when no one is watching video.
    pub fn operated_from(mut self, name: String) -> Self {
        self.operator = Some(name);
        self
    }

    pub async fn watch(
        &self,
        viewer: Viewer,
        begin_input: impl Fn(u64) -> bool + Send + Sync + 'static,
    ) -> Result<Pipe, Error> {
        let window = WindowViewer {
            binding: self.id,
            begin_input: Box::new(begin_input),
        };
        Screens::join(self.listing.events.clone(), viewer, Some(window)).await
    }

    pub async fn fence(&self, generation: u64, writer: Option<String>) -> Result<(), Error> {
        self.change(Some(self.target), generation, writer).await
    }

    pub async fn end(&self) -> Result<(), Error> {
        let result = self.change(None, 0, None).await;
        if result.is_err() {
            // A late timeout belongs only to this binding, never a newer helper or the login.
            drop(self.listing.priority.try_send(Event::AbortBinding(self.id)));
        }
        result
    }

    async fn change(
        &self,
        target: Option<WindowId>,
        generation: u64,
        writer: Option<String>,
    ) -> Result<(), Error> {
        let (reply, wait) = oneshot::channel();
        let change = Event::Fence {
            id: self.id,
            target,
            generation,
            writer,
            operator: self.operator.clone(),
            reply,
        };
        tokio::time::timeout(Duration::from_secs(3), async {
            self.listing
                .priority
                .send(change)
                .await
                .map_err(|_| Error::Stopped)?;
            if wait.await == Ok(true) {
                Ok(())
            } else {
                Err(Error::Stopped)
            }
        })
        .await
        .unwrap_or(Err(Error::Stopped))
    }
}

struct Shared {
    settings: Settings,
    live: Mutex<Running>,
    wanted: std::sync::Mutex<Wanted>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    Desktop,
    Helper,
}

#[derive(Default)]
struct Running {
    linked: Option<Linked>,
    kept: Option<(Kept, Option<String>)>,
    #[cfg(target_os = "linux")]
    login: Option<Arc<crate::WindowLogin>>,
}

struct Linked {
    events: mpsc::Sender<Event>,
    owner: Option<String>,
}

impl Screens {
    pub fn new(settings: Settings) -> Self {
        Self {
            shared: Arc::new(Shared {
                settings,
                live: Mutex::new(Running::default()),
                wanted: std::sync::Mutex::new(Wanted::Screen),
            }),
        }
    }

    pub async fn watch(&self, viewer: Viewer) -> Result<Pipe, Error> {
        let events = self.live(Start::Desktop).await?;
        Self::join(events, viewer, None).await
    }

    pub async fn windows(&self) -> Result<Listing, Error> {
        #[cfg(target_os = "macos")]
        self.access().await?;
        let events = self.live(Start::Helper).await?;
        let (reply, response) = oneshot::channel();
        events
            .send(Event::Catalog(reply))
            .await
            .map_err(|_| Error::Stopped)?;
        let (mut current, priority) = response.await.map_err(|_| Error::Stopped)?;
        if current.borrow().access.screen && current.borrow().away.is_none() {
            drop(
                tokio::time::timeout(
                    Duration::from_secs(3),
                    current.wait_for(|catalog| {
                        catalog.listed != 0 || !catalog.access.screen || catalog.away.is_some()
                    }),
                )
                .await,
            );
        }
        #[cfg(target_os = "linux")]
        let login = {
            let running = self.shared.live.lock().await;
            if !running
                .linked
                .as_ref()
                .is_some_and(|l| l.events.same_channel(&events))
            {
                return Err(Error::Stopped);
            }
            running.login.clone()
        };
        Ok(Listing {
            events,
            priority,
            current,
            #[cfg(target_os = "linux")]
            login,
        })
    }

    async fn join(
        events: mpsc::Sender<Event>,
        viewer: Viewer,
        window: Option<WindowViewer>,
    ) -> Result<Pipe, Error> {
        let (seated, closed) = oneshot::channel();
        let mailbox = Arc::new(Mailbox::default());
        let seat = SEATS.fetch_add(1, Ordering::Relaxed);
        let id = viewer.id.clone();
        events
            .send(Event::Join {
                window,
                viewer,
                seat,
                seated,
                mailbox: Arc::clone(&mailbox),
            })
            .await
            .map_err(|_| Error::Stopped)?;
        let closed = closed.await.map_err(|_| {
            if events.is_closed() {
                Error::Stopped
            } else {
                Error::Occupied
            }
        })?;
        Ok(Pipe {
            viewer: id,
            seat,
            closed,
            mailbox,
            events,
        })
    }

    pub async fn show(&self, wanted: Wanted) {
        *self
            .shared
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = wanted.clone();
        let live = self
            .shared
            .live
            .lock()
            .await
            .linked
            .as_ref()
            .map(|linked| linked.events.clone());
        if let Some(live) = live {
            drop(live.send(Event::Show(wanted)).await);
        }
    }

    pub async fn access(&self) -> Result<Access, Error> {
        let access = self.read_access().await?;
        // macOS answers a process whether it may record the screen as it was when the process
        // started, so a helper that may not record ends and a new one reads the answer now.
        if cfg!(target_os = "macos") && !access.screen && self.renew().await {
            return self.read_access().await;
        }
        Ok(access)
    }

    async fn read_access(&self) -> Result<Access, Error> {
        let events = self.live(Start::Helper).await?;
        let (reply, access) = oneshot::channel();
        events
            .send(Event::Access(reply))
            .await
            .map_err(|_| Error::Stopped)?;
        tokio::time::timeout(HELLO_LIMIT, access)
            .await
            .map_err(|_| Error::Helper("the screen helper did not answer in time".to_owned()))?
            .map_err(|_| Error::Stopped)
    }

    async fn renew(&self) -> bool {
        let mut running = self.shared.live.lock().await;
        let Some(linked) = running.linked.as_ref() else {
            return false;
        };
        let (reply, renewed) = oneshot::channel();
        if linked.events.send(Event::Renew(reply)).await.is_err() || renewed.await != Ok(true) {
            return false;
        }
        running.linked = None;
        true
    }

    pub async fn ask(&self) -> Result<(), Error> {
        self.live(Start::Helper)
            .await?
            .send(Event::Ask)
            .await
            .map_err(|_| Error::Stopped)
    }

    pub async fn stop(&self) {
        let (linked, kept) = {
            let mut running = self.shared.live.lock().await;
            (running.linked.take(), running.kept.take())
        };
        if let Some(linked) = linked {
            drop(linked.events.send(Event::Stop).await);
        }
        drop(kept);
    }

    pub fn keeps_a_desktop(&self) -> bool {
        self.shared
            .live
            .try_lock()
            .map_or(true, |running| running.keeps_a_desktop())
    }

    async fn live(&self, starting: Start) -> Result<mpsc::Sender<Event>, Error> {
        let mut running = self.shared.live.lock().await;
        let owner = self.shared.settings.owner.borrow().clone();
        if let Some(linked) = running
            .linked
            .as_ref()
            .filter(|linked| !linked.events.is_closed() && linked.owner == owner)
        {
            return Ok(linked.events.clone());
        }
        if let Some(earlier) = running.linked.take() {
            drop(earlier.events.send(Event::Stop).await);
        }
        if running
            .kept
            .as_ref()
            .is_some_and(|(_, served)| *served != owner)
        {
            running.kept = None;
        }
        let started = match start(
            &self.shared.settings,
            &mut running,
            owner.as_ref(),
            starting,
        )
        .await
        {
            Ok(started) => started,
            Err(error) => {
                (self.shared.settings.problem)(&format!("the screen did not start: {error}"));
                return Err(error);
            }
        };
        let (events, receiver) = mpsc::channel(EVENTS);
        let wanted = self
            .shared
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let calls = Calls {
            notice: Arc::clone(&self.shared.settings.notice),
            stopped: Arc::clone(&self.shared.settings.stopped),
            problem: Arc::clone(&self.shared.settings.problem),
        };
        let (live, reader) = Live::new(
            started,
            wanted,
            calls,
            owner.clone(),
            self.shared.settings.owner.clone(),
        );
        tokio::spawn(live.run(reader, receiver));
        running.linked = Some(Linked {
            events: events.clone(),
            owner,
        });
        drop(running);
        Ok(events)
    }
}

#[cfg(target_os = "linux")]
use crate::desktop::Kept;
#[cfg(target_os = "linux")]
pub(crate) use crate::desktop::Showing;
#[cfg(not(target_os = "linux"))]
type Kept = std::convert::Infallible;
#[cfg(not(target_os = "linux"))]
pub(crate) type Showing = std::convert::Infallible;

#[cfg(target_os = "linux")]
pub(crate) async fn desktop_ended(showing: &mut Option<Showing>) {
    match showing {
        Some(showing) => showing.ended().await,
        None => std::future::pending().await,
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) async fn desktop_ended(_: &mut Option<Showing>) {
    std::future::pending::<()>().await;
}

#[cfg(not(target_os = "linux"))]
impl Running {
    const fn keeps_a_desktop(&self) -> bool {
        self.kept.is_some()
    }
}

#[cfg(target_os = "linux")]
impl Running {
    fn keeps_a_desktop(&self) -> bool {
        self.kept.as_ref().is_some_and(|(kept, _)| kept.runs())
    }

    async fn enter(
        &mut self,
        settings: &Settings,
        helper: &mut Command,
        owner: Option<&String>,
        starting: Start,
    ) -> Result<Option<Showing>, Error> {
        match tokio::task::spawn_blocking(crate::Screen::find)
            .await
            .ok()
            .flatten()
        {
            Some(crate::Screen::Display(desktop)) => {
                self.kept = None;
                self.login = desktop.window_login().map(Arc::new);
                desktop.enter_helper(helper);
                Ok(None)
            }
            Some(crate::Screen::Virtual(installed)) => {
                let kept = match self.kept.take() {
                    Some((kept, _)) if kept.runs() => kept,
                    _ if starting == Start::Desktop => {
                        Kept::start(&installed, Arc::clone(&settings.problem)).await?
                    }
                    _ => {
                        return Err(Error::Helper(
                            "the desktop of a virtual screen starts only for a viewer".to_owned(),
                        ));
                    }
                };
                self.login = kept.desktop().window_login().map(Arc::new);
                kept.desktop().enter_helper(helper);
                helper.arg("--virtual");
                let showing = kept.show();
                self.kept = Some((kept, owner.cloned()));
                Ok(Some(showing))
            }
            None => Err(Error::Helper(
                "the account has no screen to share".to_owned(),
            )),
        }
    }
}

pub(crate) type Reading = Box<dyn AsyncRead + Send + Unpin>;
pub(crate) type Writing = Box<dyn AsyncWrite + Send + Unpin>;

pub(crate) struct Started {
    pub(crate) reader: Reading,
    pub(crate) writer: Writing,
    pub(crate) child: Option<tokio::process::Child>,
    pub(crate) showing: Option<Showing>,
    pub(crate) encodable: Vec<stream::Codec>,
    pub(crate) largest: (u32, u32),
    pub(crate) access: Access,
    pub(crate) away: Option<Away>,
}

async fn start(
    settings: &Settings,
    running: &mut Running,
    owner: Option<&String>,
    starting: Start,
) -> Result<Started, Error> {
    let token = token()?;
    let mut helper = Command::new(&settings.helper);
    helper
        .arg("--token")
        .arg(&token)
        .args(&settings.arguments)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(target_os = "linux")]
    let showing = running
        .enter(settings, &mut helper, owner, starting)
        .await?;
    #[cfg(not(target_os = "linux"))]
    let showing = {
        let _ = (running, owner, starting);
        None
    };
    let mut child = helper.spawn()?;
    let (Some(writer), Some(reader)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Error::Helper("it has no pipes".to_owned()));
    };
    hello(
        Box::new(reader),
        Box::new(writer),
        Some(child),
        showing,
        &token,
    )
    .await
}

async fn hello(
    mut reader: Reading,
    writer: Writing,
    child: Option<tokio::process::Child>,
    showing: Option<Showing>,
    token: &str,
) -> Result<Started, Error> {
    let hello = tokio::time::timeout(HELLO_LIMIT, link::read::<FromHelper>(&mut reader))
        .await
        .map_err(|_| Error::Helper("it said nothing".to_owned()))??;
    match hello {
        Some(Message::Said(FromHelper::Hello {
            token: said,
            version,
            encodable,
            largest,
            access,
            away,
        })) if said == token && version == VERSION => Ok(Started {
            reader,
            writer,
            child,
            showing,
            encodable,
            largest,
            access,
            away,
        }),
        Some(Message::Said(FromHelper::Failed { problem, .. })) => Err(Error::Helper(problem)),
        _ => Err(Error::Helper("it is another version".to_owned())),
    }
}

fn token() -> io::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)?;
    let mut text = String::with_capacity(64);
    for byte in bytes {
        write!(text, "{byte:02x}").map_err(io::Error::other)?;
    }
    Ok(text)
}

pub struct Pipe {
    viewer: String,
    seat: u64,
    closed: oneshot::Receiver<()>,
    mailbox: Arc<Mailbox>,
    events: mpsc::Sender<Event>,
}

impl Pipe {
    pub async fn send(&self, message: &[u8]) -> Result<(), Error> {
        let message = viewer::from_json::<ToScreen>(message).ok_or(Error::Malformed)?;
        self.events
            .send(Event::Message {
                viewer: self.viewer.clone(),
                seat: self.seat,
                message,
            })
            .await
            .map_err(|_| Error::Stopped)
    }

    pub async fn receive(&mut self) -> Option<Bytes> {
        loop {
            if self.closed.is_terminated()
                || matches!(
                    self.closed.try_recv(),
                    Err(oneshot::error::TryRecvError::Closed)
                )
            {
                return None;
            }
            if let Some(state) = self.mailbox.take() {
                return Some(viewer::json(&state));
            }
            if let Some(message) = self.mailbox.pictures.take() {
                return Some(message);
            }
            tokio::select! {
                () = self.mailbox.ready.notified() => {}
                _ = &mut self.closed => return None,
            }
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let leave = Event::Leave {
            viewer: std::mem::take(&mut self.viewer),
            seat: self.seat,
        };
        if let Err(mpsc::error::TrySendError::Full(leave)) = self.events.try_send(leave) {
            let events = self.events.clone();
            tokio::spawn(async move { drop(events.send(leave).await) });
        }
    }
}
