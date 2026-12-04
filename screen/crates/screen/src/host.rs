use std::{
    ffi::OsString,
    fmt,
    fmt::Write as _,
    io,
    path::PathBuf,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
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

#[cfg(target_os = "macos")]
use crate::{handover, signature::Signer};
use crate::{
    link::{self, Access, Away, FromHelper, Message, Notice, Question, VERSION},
    live::{Calls, Event, Live, Mailbox, Wanted},
    wire::ToScreen,
};

const EVENTS: usize = 1024;
const VIEWER_QUEUE: usize = 1024;
#[cfg(target_os = "macos")]
const CONNECT_LIMIT: Duration = Duration::from_secs(30);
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
    Malformed,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Helper(problem) => write!(formatter, "the screen helper failed: {problem}"),
            Self::Stopped => formatter.write_str("the screen stopped"),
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

struct Shared {
    settings: Settings,
    live: Mutex<Running>,
    wanted: std::sync::Mutex<Wanted>,
    control_waits: AtomicBool,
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
                control_waits: AtomicBool::new(false),
            }),
        }
    }

    pub async fn watch(&self, viewer: Viewer) -> Result<Pipe, Error> {
        let events = self.live(Start::Desktop).await?;
        let (outgoing, incoming) = mpsc::channel(VIEWER_QUEUE);
        let mailbox = Arc::new(Mailbox::default());
        let seat = SEATS.fetch_add(1, Ordering::Relaxed);
        let id = viewer.id.clone();
        events
            .send(Event::Join {
                viewer,
                seat,
                outgoing,
                mailbox: Arc::clone(&mailbox),
            })
            .await
            .map_err(|_| Error::Stopped)?;
        Ok(Pipe {
            viewer: id,
            seat,
            incoming,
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
        let mut access = self.read_access().await?;
        if !cfg!(target_os = "macos") {
            return Ok(access);
        }
        // macOS answers a process whether it may record the screen as it was when the process
        // started, so a helper that may not record ends and a new one reads the answer now.
        if !access.screen && self.renew().await {
            access = self.read_access().await?;
        }
        if access.screen
            && !access.input
            && self.shared.control_waits.swap(false, Ordering::Relaxed)
        {
            self.ask().await?;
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
        access.await.map_err(|_| Error::Stopped)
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
        let events = self.live(Start::Helper).await?;
        let (reply, waits) = oneshot::channel();
        events
            .send(Event::Ask(reply))
            .await
            .map_err(|_| Error::Stopped)?;
        let waits = waits.await.map_err(|_| Error::Stopped)?;
        self.shared.control_waits.store(waits, Ordering::Relaxed);
        Ok(())
    }

    pub async fn allow(&self, question: Question, vouch: Option<String>) -> Result<bool, Error> {
        let events = self.live(Start::Helper).await?;
        let (reply, answer) = oneshot::channel();
        events
            .send(Event::Allow {
                question,
                vouch,
                reply,
            })
            .await
            .map_err(|_| Error::Stopped)?;
        answer.await.map_err(|_| Error::Stopped)?
    }

    pub async fn forget(&self) -> Result<(), Error> {
        self.shared.control_waits.store(false, Ordering::Relaxed);
        if !cfg!(target_os = "macos") {
            self.stop().await;
            return Ok(());
        }
        let events = self.live(Start::Helper).await?;
        self.shared.live.lock().await.linked.take();
        events.send(Event::Forget).await.map_err(|_| Error::Stopped)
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

/// Launch Services opens the helper, so macOS asks for its permissions under the helper's name.
#[cfg(target_os = "macos")]
async fn start(
    settings: &Settings,
    _running: &mut Running,
    _owner: Option<&String>,
    _starting: Start,
) -> Result<Started, Error> {
    let token = token()?;
    let signer = Signer::own()
        .ok_or_else(|| Error::Helper("the host cannot tell who signed it".to_owned()))?;
    let name = format!("com.kodosi.screen.{}", &token[..12]);
    let offer = handover::Offer::new(&name)?;
    let (link, helper_end) = std::os::unix::net::UnixStream::pair()?;
    let opened = Command::new("/usr/bin/open")
        .args(["-g", "-n", "-a"])
        .arg(&settings.helper)
        .arg("--args")
        .arg("--link")
        .arg(&name)
        .arg("--token")
        .arg(&token)
        .args(&settings.arguments)
        .status()
        .await?;
    if !opened.success() {
        return Err(Error::Helper(format!("it did not open: {opened}")));
    }
    tokio::task::spawn_blocking(move || offer.hand(helper_end.into(), CONNECT_LIMIT, &signer))
        .await
        .map_err(|_| Error::Stopped)?
        .map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut {
                Error::Helper("it did not connect".to_owned())
            } else {
                error.into()
            }
        })?;
    link.set_nonblocking(true)?;
    let (reader, writer) = tokio::net::UnixStream::from_std(link)?.into_split();
    hello(Box::new(reader), Box::new(writer), None, None, &token).await
}

#[cfg(not(target_os = "macos"))]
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
        Some(Message::Said(FromHelper::Failed { problem })) => Err(Error::Helper(problem)),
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
    incoming: mpsc::Receiver<Bytes>,
    mailbox: Arc<Mailbox>,
    events: mpsc::Sender<Event>,
}

impl Pipe {
    pub async fn send(&self, message: &[u8]) -> Result<(), Error> {
        let message = viewer::from_json::<ToScreen>(message).ok_or(Error::Malformed)?;
        self.events
            .send(Event::Message {
                viewer: self.viewer.clone(),
                message,
            })
            .await
            .map_err(|_| Error::Stopped)
    }

    pub async fn receive(&mut self) -> Option<Bytes> {
        loop {
            if let Some(state) = self.mailbox.take() {
                return Some(viewer::json(&state));
            }
            tokio::select! {
                biased;
                () = self.mailbox.ready.notified() => {}
                picture = self.incoming.recv() => return picture,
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
