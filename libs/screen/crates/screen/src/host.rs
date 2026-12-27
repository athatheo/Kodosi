use std::{
    ffi::OsString,
    fmt, io,
    path::PathBuf,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use stream::{
    pipe::{self, Steps},
    viewer::{self, Viewer},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    process::Command,
    sync::{Mutex, oneshot, watch},
};

use crate::{
    link::{self, Access, Away, FromHelper, Message, Notice, VERSION, Window, WindowId},
    live::{Bind, Calls, Live, Wanted, WindowViewer},
};

const STEPS: usize = 1024;
const HELLO_LIMIT: Duration = Duration::from_secs(15);
static BINDINGS: AtomicU64 = AtomicU64::new(1);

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
}

#[derive(Clone)]
pub struct Listing {
    live: Steps<Live>,
    pub current: watch::Receiver<Catalog>,
    #[cfg(target_os = "linux")]
    pub login: Option<Arc<crate::WindowLogin>>,
}

impl Listing {
    pub fn bind(&self, target: WindowId) -> Binding {
        Binding {
            listing: self.clone(),
            target,
            id: BINDINGS.fetch_add(1, Ordering::Relaxed),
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
        join(self.listing.live.clone(), viewer, Some(window)).await
    }

    pub async fn fence(&self, generation: u64, writer: Option<String>) -> Result<(), Error> {
        self.change(Some(self.target), generation, writer).await
    }

    pub async fn end(&self) -> Result<(), Error> {
        self.change(None, 0, None).await
    }

    async fn change(
        &self,
        target: Option<WindowId>,
        generation: u64,
        writer: Option<String>,
    ) -> Result<(), Error> {
        let wish = Bind {
            id: self.id,
            target,
            generation,
            writer,
            operator: self.operator.clone(),
        };
        let (reply, agreed) = oneshot::channel();
        self.listing
            .live
            .tell(move |live| live.bind(wish, reply))
            .await;
        match agreed.await {
            Ok(true) => Ok(()),
            _ => Err(Error::Stopped),
        }
    }
}

/// Releasing the pipe frees the viewer's slot even during this wait.
async fn join(
    live: Steps<Live>,
    viewer: Viewer,
    window: Option<WindowViewer>,
) -> Result<Pipe, Error> {
    let (pipe, place) = pipe::Pipe::new(viewer, live.clone());
    match live.ask(move |live| live.join(place, window)).await {
        Some(true) => Ok(Pipe(pipe)),
        Some(false) => Err(Error::Occupied),
        None => Err(Error::Stopped),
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
    live: Steps<Live>,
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
        join(self.live(Start::Desktop).await?, viewer, None).await
    }

    pub async fn windows(&self) -> Result<Listing, Error> {
        let (live, _) = self.look().await?;
        let current = live.ask(|live| live.catalog.subscribe()).await;
        #[cfg(target_os = "linux")]
        let login = {
            let running = self.shared.live.lock().await;
            let linked = running.linked.as_ref();
            if !linked.is_some_and(|linked| linked.live.same(&live)) {
                return Err(Error::Stopped);
            }
            running.login.clone()
        };
        Ok(Listing {
            live,
            current: current.ok_or(Error::Stopped)?,
            #[cfg(target_os = "linux")]
            login,
        })
    }

    pub async fn show(&self, wanted: Wanted) {
        *self
            .shared
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = wanted.clone();
        let running = self.shared.live.lock().await;
        let live = running.linked.as_ref().map(|linked| linked.live.clone());
        drop(running);
        if let Some(live) = live {
            live.tell(move |live| live.want(wanted)).await;
        }
    }

    pub async fn access(&self) -> Result<Access, Error> {
        Ok(self.look().await?.1)
    }

    /// Starts the helper if none runs, and has it look at the computer again.
    async fn look(&self) -> Result<(Steps<Live>, Access), Error> {
        let looked = self.look_once().await?;
        // macOS answers a process whether it may record the screen as it was when the process
        // started, so a helper that may not record ends and a new one reads the answer now.
        if cfg!(target_os = "macos") && !looked.1.screen && self.renew().await {
            return self.look_once().await;
        }
        Ok(looked)
    }

    async fn look_once(&self) -> Result<(Steps<Live>, Access), Error> {
        let live = self.live(Start::Helper).await?;
        let (reply, access) = oneshot::channel();
        live.tell(move |live| live.look(reply)).await;
        let access = tokio::time::timeout(HELLO_LIMIT, access)
            .await
            .map_err(|_| Error::Helper("the screen helper did not answer in time".to_owned()))?
            .map_err(|_| Error::Stopped)?;
        Ok((live, access))
    }

    async fn renew(&self) -> bool {
        let mut running = self.shared.live.lock().await;
        let Some(linked) = &running.linked else {
            return false;
        };
        let renewed = linked.live.ask(Live::renew).await == Some(true);
        if renewed {
            running.linked = None;
        }
        renewed
    }

    pub async fn ask(&self) -> Result<(), Error> {
        let live = self.live(Start::Helper).await?;
        live.ask(Live::ask).await.ok_or(Error::Stopped)
    }

    pub async fn stop(&self) {
        let (linked, kept) = {
            let mut running = self.shared.live.lock().await;
            (running.linked.take(), running.kept.take())
        };
        if let Some(linked) = linked {
            linked.live.tell(Live::stop).await;
        }
        drop(kept);
    }

    pub fn keeps_a_desktop(&self) -> bool {
        self.shared
            .live
            .try_lock()
            .map_or(true, |running| running.keeps_a_desktop())
    }

    async fn live(&self, starting: Start) -> Result<Steps<Live>, Error> {
        let mut running = self.shared.live.lock().await;
        let owner = self.shared.settings.owner.borrow().clone();
        if let Some(linked) = running
            .linked
            .as_ref()
            .filter(|linked| !linked.live.is_closed() && linked.owner == owner)
        {
            return Ok(linked.live.clone());
        }
        if let Some(earlier) = running.linked.take() {
            earlier.live.tell(Live::stop).await;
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
        let (steps, taken) = Steps::new(STEPS);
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
        let (live, reader) = Live::new(started, wanted, calls, owner.clone());
        let owners = self.shared.settings.owner.clone();
        tokio::spawn(live.run(reader, taken, owners));
        running.linked = Some(Linked {
            live: steps.clone(),
            owner,
        });
        drop(running);
        Ok(steps)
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
    let mut helper = Command::new(&settings.helper);
    helper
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
    hello(Box::new(reader), Box::new(writer), Some(child), showing).await
}

async fn hello(
    mut reader: Reading,
    writer: Writing,
    child: Option<tokio::process::Child>,
    showing: Option<Showing>,
) -> Result<Started, Error> {
    let hello = tokio::time::timeout(HELLO_LIMIT, link::read::<FromHelper>(&mut reader))
        .await
        .map_err(|_| Error::Helper("it said nothing".to_owned()))??;
    match hello {
        Some(Message::Said(FromHelper::Hello {
            version,
            encodable,
            largest,
            access,
            away,
        })) if version == VERSION => Ok(Started {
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

pub struct Pipe(pipe::Pipe<Live>);

impl Pipe {
    pub async fn send(&self, message: &[u8]) -> Result<(), Error> {
        let said = viewer::from_json(message).ok_or(Error::Malformed)?;
        self.0.send(said).await.then_some(()).ok_or(Error::Stopped)
    }

    pub async fn receive(&mut self) -> Option<Bytes> {
        self.0.receive().await
    }
}
