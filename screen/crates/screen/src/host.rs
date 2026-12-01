//! The host side: starts the helper when the first viewer comes and gives each viewer a pipe.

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
/// A helper that runs as the host's child says hello once it reached the desktop, which takes
/// a while on a busy computer.
const HELLO_LIMIT: Duration = Duration::from_secs(15);
/// Join number, so that a closing pipe only removes its own seat and not a reconnected one.
static SEATS: AtomicU64 = AtomicU64::new(1);

pub struct Settings {
    /// The `Kodosi Screen` app on a Mac, its program elsewhere.
    pub helper: PathBuf,
    /// Passed on to the helper.
    pub arguments: Vec<OsString>,
    /// Tells the person at the computer who watches.
    pub notice: Arc<dyn Fn(&[String]) -> Notice + Send + Sync>,
    /// Called when the sharing ends at the computer: the person stopped it there, or the helper
    /// does not serve the host's account.
    pub stopped: Arc<dyn Fn() + Send + Sync>,
    /// Tells the host's log what went wrong with the screen.
    pub problem: Arc<dyn Fn(&str) + Send + Sync>,
    /// The key of the account that the host serves, `None` while nobody is signed in. A helper
    /// that guards the computer serves it only once the person at the computer allowed it.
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

/// The computer's screen for every terminal on it: one helper and one capture, which all
/// viewers share.
#[derive(Clone)]
pub struct Screens {
    shared: Arc<Shared>,
}

struct Shared {
    settings: Settings,
    live: Mutex<Running>,
    wanted: std::sync::Mutex<Wanted>,
}

/// What a request starts where no helper runs. Only a viewer starts the desktop of a virtual
/// screen, which costs a whole desktop.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    /// The helper, and the desktop of a virtual screen where none runs.
    Desktop,
    /// The helper alone.
    Helper,
}

#[derive(Default)]
struct Running {
    linked: Option<Linked>,
    /// The virtual screen that helpers show, which stays between them, and the account that it
    /// served.
    kept: Option<(Kept, Option<String>)>,
}

/// A running screen and the account that it serves.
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

    /// Shows a window whose app or title holds `wanted`'s words on every view, or the main
    /// display.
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

    /// What macOS lets the helper do, which starts it when it is not running.
    pub async fn access(&self) -> Result<Access, Error> {
        let events = self.live(Start::Helper).await?;
        let (reply, access) = oneshot::channel();
        events
            .send(Event::Access(reply))
            .await
            .map_err(|_| Error::Stopped)?;
        access.await.map_err(|_| Error::Stopped)
    }

    /// Shows the person at the computer macOS's prompts for what the helper may not do yet.
    pub async fn ask(&self) -> Result<(), Error> {
        let events = self.live(Start::Helper).await?;
        events.send(Event::Ask).await.map_err(|_| Error::Stopped)
    }

    /// Whether the person at the computer lets the devices of the host's account see and control
    /// it. A helper that guards the computer asks them in `question`'s words unless they allowed
    /// the account before, only with the `vouch` of Kodosi's app for their click, and this waits
    /// for their answer as long as they take.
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

    /// Ends every view, has the helper forget every account that the person at the computer
    /// allowed, and quits it. Only a Mac's helper keeps answers, which it is started for.
    pub async fn forget(&self) -> Result<(), Error> {
        if !cfg!(target_os = "macos") {
            self.stop().await;
            return Ok(());
        }
        let events = self.live(Start::Helper).await?;
        self.shared.live.lock().await.linked.take();
        events.send(Event::Forget).await.map_err(|_| Error::Stopped)
    }

    /// Ends every view, quits the helper and ends a virtual screen.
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

    /// Whether a desktop runs on a virtual screen, whose apps would close with the host.
    pub fn keeps_a_desktop(&self) -> bool {
        self.shared
            .live
            .try_lock()
            .map_or(true, |running| running.keeps_a_desktop())
    }

    /// The screen of the account that the host serves now, which starts the helper for it.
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
        // The apps on a virtual screen are the last account's.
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
/// Only Linux starts a desktop on a virtual screen.
#[cfg(not(target_os = "linux"))]
type Kept = std::convert::Infallible;
#[cfg(not(target_os = "linux"))]
pub(crate) type Showing = std::convert::Infallible;

/// Waits until the desktop on the virtual screen that the helper shows ends, as when the person
/// logs out of it.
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

    /// Brings `helper` into the screen of the account: its display, else the virtual screen that
    /// keeps its desktop, which starts when none runs. An account that gets a display ends its
    /// virtual screen.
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
                desktop.enter(helper);
                if desktop.on_x11() {
                    helper.arg("--x11");
                }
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
                kept.desktop().enter(helper);
                helper.args(["--x11", "--virtual"]);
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

/// The helper's end of the link: a socket on a Mac, the helper's own pipes elsewhere.
pub(crate) type Reading = Box<dyn AsyncRead + Send + Unpin>;
pub(crate) type Writing = Box<dyn AsyncWrite + Send + Unpin>;

/// A connected helper and what it said first.
pub(crate) struct Started {
    pub(crate) reader: Reading,
    pub(crate) writer: Writing,
    /// The helper where the host runs it as its child, which ends with the screen.
    pub(crate) child: Option<tokio::process::Child>,
    /// The helper's hold on the virtual screen that it shows.
    pub(crate) showing: Option<Showing>,
    pub(crate) encodable: Vec<stream::Codec>,
    pub(crate) largest: (u32, u32),
    pub(crate) access: Access,
    pub(crate) away: Option<Away>,
}

/// Opens the helper through Launch Services, so that macOS asks for its permissions in its own
/// name rather than in the name of the app that started the host, and hands it the link.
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

/// Runs the helper as the host's child, linked through its standard input and output.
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

    /// Returns the next message for the viewer, the newest state before waiting frames.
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
        // A lost leave would keep the screen captured and encoded for a viewer who is gone.
        if let Err(mpsc::error::TrySendError::Full(leave)) = self.events.try_send(leave) {
            let events = self.events.clone();
            tokio::spawn(async move { drop(events.send(leave).await) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_viewer_leaves_even_while_the_screen_is_behind() {
        let (events, mut heard) = mpsc::channel(1);
        events.try_send(Event::Stop).unwrap();
        let (_, incoming) = mpsc::channel(1);
        drop(Pipe {
            viewer: "viewer".to_owned(),
            seat: 3,
            incoming,
            mailbox: Arc::default(),
            events,
        });
        assert!(matches!(heard.recv().await, Some(Event::Stop)));
        assert!(matches!(
            heard.recv().await,
            Some(Event::Leave { seat: 3, .. })
        ));
    }
}
