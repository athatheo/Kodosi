//! The signed-in person's notebook on this device. Their views read and write it through the
//! runtime, and it syncs its units with the person's other devices through their notes project,
//! so that no computer has to be online.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use notes::{Notes, Push};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::Instant,
};
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use crate::{
    diagnostics::Repeats,
    network::{self, BackendClient, Backoff, NoteWrite, NotesPage},
};

const FOLDER: &str = "notes";
/// Debounce for pushing changes: the person is taken to have stopped writing once nothing has
/// changed for this long.
const QUIET: Duration = Duration::from_millis(1500);
const SAID: usize = 64;

/// Messages from a notebook for its views.
struct Said {
    generation: u64,
    frames: Vec<String>,
}

/// Where the messages of one open notebook go.
#[derive(Clone)]
struct Voice {
    saying: mpsc::Sender<Said>,
    generation: u64,
}

impl Voice {
    /// Runs on the notebook's thread.
    fn say(&self, frames: Vec<String>) {
        if !frames.is_empty() {
            let said = Said {
                generation: self.generation,
                frames,
            };
            drop(self.saying.blocking_send(said));
        }
    }
}

/// What the runtime has requested of the [`Trade`] since the trade last checked.
#[derive(Default)]
struct Asked {
    changed: Option<Instant>,
    hurry: bool,
    noticed: bool,
    read: bool,
    newest: u64,
}

/// Work on the notebook. Its files are written as part of the work, so the work runs on a thread
/// of the notebook's own, off the runtime's task, which also carries what people type.
type Job = Box<dyn FnOnce(&mut Notes) + Send>;

/// The state of an open notebook that the runtime and its [`Trade`] share.
struct Desk {
    jobs: mpsc::UnboundedSender<Job>,
    asked: Mutex<Asked>,
    news: Notify,
    voice: Voice,
    quiet: Duration,
}

impl Desk {
    /// Opens the notebook in `folder` on its thread, which does the work in the order asked.
    fn open(
        folder: PathBuf,
        voice: Voice,
        quiet: Duration,
        unopened: Arc<Mutex<Repeats>>,
    ) -> io::Result<Self> {
        let (jobs, mut work) = mpsc::unbounded_channel::<Job>();
        std::thread::Builder::new()
            .name("notes".to_owned())
            .spawn(move || {
                let opened =
                    kodosi_os::fs::create_private_dir(&folder).and_then(|()| Notes::open(&folder));
                let mut failures = unopened.lock().unwrap_or_else(PoisonError::into_inner);
                let mut notes = match opened {
                    Ok(notes) => notes,
                    Err(error) => {
                        if failures.new_failure(&error) {
                            tracing::warn!(%error, "the notes of this account did not open");
                        }
                        return;
                    }
                };
                failures.worked();
                drop(failures);
                while let Some(job) = work.blocking_recv() {
                    job(&mut notes);
                }
            })?;
        Ok(Self {
            jobs,
            asked: Mutex::default(),
            news: Notify::new(),
            voice,
            quiet,
        })
    }

    /// The notebook did not open, so it does no work.
    fn closed(&self) -> bool {
        self.jobs.is_closed()
    }

    fn give(&self, job: impl FnOnce(&mut Notes) + Send + 'static) {
        drop(self.jobs.send(Box::new(job)));
    }

    async fn work<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Notes) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let (done, result) = oneshot::channel();
        self.give(move |notes| drop(done.send(job(notes))));
        result
            .await
            .map_err(|_| io::Error::other("the notes closed"))?
    }

    fn ask(&self, change: impl FnOnce(&mut Asked)) {
        change(&mut self.asked.lock().unwrap_or_else(PoisonError::into_inner));
        self.news.notify_one();
    }

    fn asked(&self) -> Asked {
        std::mem::take(&mut self.asked.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether the person is writing again and nothing has asked to push their changes without
    /// the debounce.
    fn writing(&self) -> bool {
        let asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        !asked.hurry && asked.changed.is_some_and(|at| at.elapsed() < self.quiet)
    }

    /// Takes the units of a page one at a time, so that a view's message waits for one unit at
    /// most.
    async fn take(&self, page: NotesPage, start_over: bool) -> io::Result<()> {
        if start_over {
            self.work(Notes::start_over).await?;
        }
        for unit in page.units {
            let voice = self.voice.clone();
            self.work(move |notes| {
                voice.say(notes.fetched(&unit.unit, unit.version, &unit.bytes)?);
                Ok(())
            })
            .await?;
        }
        Ok(())
    }

    /// Tells the views whether the other devices have room for more of the notebook.
    async fn full(&self, full: bool) -> io::Result<()> {
        let voice = self.voice.clone();
        self.work(move |notes| {
            voice.say(notes.full(full));
            Ok(())
        })
        .await
    }
}

struct Open {
    user: Uuid,
    desk: Arc<Desk>,
    _trade: DropGuard,
}

pub(crate) struct Notebook {
    folder: PathBuf,
    saying: mpsc::Sender<Said>,
    sayings: mpsc::Receiver<Said>,
    generation: u64,
    open: Option<Open>,
    unopened: Arc<Mutex<Repeats>>,
    quiet: Duration,
}

impl Notebook {
    pub(crate) fn load(data_root: &Path) -> Self {
        let (saying, sayings) = mpsc::channel(SAID);
        Self {
            folder: data_root.join(FOLDER),
            saying,
            sayings,
            generation: 0,
            open: None,
            unopened: Arc::new(Mutex::new(Repeats::new())),
            quiet: QUIET,
        }
    }

    /// Opens the account's notebook and closes the previous account's. Returns `true` if a
    /// different notebook opens now.
    pub(crate) fn account(&mut self, user: Option<Uuid>, network: &BackendClient) -> bool {
        // A notebook that did not open tries again.
        self.open.take_if(|open| open.desk.closed());
        if self.open.as_ref().map(|open| open.user) == user {
            return false;
        }
        self.open = None;
        self.generation += 1;
        let Some(user) = user else {
            return false;
        };
        let voice = Voice {
            saying: self.saying.clone(),
            generation: self.generation,
        };
        let folder = self.folder.join(user.to_string());
        let desk = match Desk::open(folder, voice, self.quiet, Arc::clone(&self.unopened)) {
            Ok(desk) => Arc::new(desk),
            Err(error) => {
                tracing::warn!(%error, "the notes of this account did not open");
                return false;
            }
        };
        let trade = Trade {
            network: network.clone(),
            heard_file: self.folder.join(format!("{user}.heard.json")),
            heard: None,
            desk: Arc::clone(&desk),
        };
        let closed = CancellationToken::new();
        let ended = closed.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = ended.cancelled() => {}
                () = trade.run() => {}
            }
        });
        self.open = Some(Open {
            user,
            desk,
            _trade: closed.drop_guard(),
        });
        true
    }

    /// Passes a view's message to the notebook. Its answers come from [`Self::said`].
    pub(crate) fn frame(&self, frame: &str) {
        let Some(open) = &self.open else {
            return;
        };
        let (frame, voice) = (frame.to_owned(), open.desk.voice.clone());
        open.desk.give(move |notes| match notes.frame(&frame) {
            Ok(frames) => voice.say(frames),
            Err(error) => tracing::warn!(%error, "the notes did not keep what a view sent"),
        });
        open.desk.ask(|asked| asked.changed = Some(Instant::now()));
    }

    pub(crate) fn suggest(&self, names: Vec<String>) {
        if let Some(open) = &self.open {
            let voice = open.desk.voice.clone();
            open.desk.give(move |notes| voice.say(notes.suggest(names)));
        }
    }

    /// The notes project changed on the server, up to `sequence` if the server gave one.
    pub(crate) fn project_changed(&self, sequence: Option<u64>) {
        if let Some(open) = &self.open {
            open.desk.ask(|asked| {
                asked.noticed = true;
                match sequence {
                    Some(sequence) => asked.newest = asked.newest.max(sequence),
                    None => asked.read = true,
                }
            });
        }
    }

    /// The device is about to lose its network, so what the person wrote is pushed without the
    /// debounce.
    pub(crate) fn hurry(&self) {
        if let Some(open) = &self.open {
            open.desk.ask(|asked| asked.hurry = true);
        }
    }

    /// Waits for the next messages for the views, from the notebook's answers to them and from
    /// what the other devices wrote. Messages from a notebook that has since closed are dropped.
    pub(crate) async fn said(&mut self) -> Vec<String> {
        while let Some(said) = self.sayings.recv().await {
            if said.generation == self.generation {
                return said.frames;
            }
        }
        std::future::pending().await
    }
}

/// The sync cursor: how far into a notes project this device has read, and how many of the
/// notebook's units the project held at that point.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Heard {
    project: Uuid,
    sequence: u64,
    units: usize,
}

impl Heard {
    /// The saved cursor that a [`Trade`] starts from. If the notebook lost a unit on this device,
    /// the cursor is rewound so the whole project, which still has the unit, is read again.
    fn kept(file: &Path, notes: &Notes) -> Option<Self> {
        let heard: Self = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        let sequence = if heard.units > traded(notes) {
            0
        } else {
            heard.sequence
        };
        Some(Self { sequence, ..heard })
    }
}

/// How many of a notebook's units the project holds.
fn traded(notes: &Notes) -> usize {
    notes.versions().filter(|(_, version)| *version > 0).count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Read,
    Write,
}

/// Syncs the units of one open notebook with the person's notes project.
struct Trade {
    network: BackendClient,
    desk: Arc<Desk>,
    heard_file: PathBuf,
    heard: Option<Heard>,
}

impl Trade {
    async fn run(mut self) {
        let file = self.heard_file.clone();
        let Ok(heard) = self
            .desk
            .work(move |notes| Ok(Heard::kept(&file, notes)))
            .await
        else {
            return;
        };
        self.heard = heard;
        let link = Arc::clone(&self.network.inner.link);
        let mut backoff = Backoff::new();
        let mut failure = Repeats::new();
        let mut read = true;
        let mut unsent = true;
        let mut quiet_until = Instant::now();
        let mut retry_at: Option<Instant> = None;
        loop {
            if link.in_background() {
                link.until_background(false).await;
                retry_at = None;
            }
            let asked = self.desk.asked();
            if let Some(changed) = asked.changed {
                unsent = true;
                quiet_until = changed + self.desk.quiet;
            }
            if asked.hurry {
                quiet_until = Instant::now();
            }
            if asked.noticed {
                unsent = true;
                retry_at = None;
                read |= asked.read || self.heard.is_none_or(|heard| asked.newest > heard.sequence);
            }
            let now = Instant::now();
            let step = if retry_at.is_some_and(|at| at > now) {
                None
            } else if read {
                Some(Step::Read)
            } else if unsent && quiet_until <= now {
                Some(Step::Write)
            } else {
                None
            };
            let Some(step) = step else {
                let due = if read {
                    retry_at
                } else if unsent {
                    Some(retry_at.map_or(quiet_until, |at| at.max(quiet_until)))
                } else {
                    None
                };
                tokio::select! {
                    () = self.desk.news.notified() => {}
                    () = link.until_background(true) => {}
                    () = tokio::time::sleep_until(due.unwrap_or(now)), if due.is_some() => {}
                }
                continue;
            };
            let done = match step {
                Step::Read => self.read().await,
                Step::Write => self.write().await,
            };
            match done {
                Ok(()) => {
                    // A write follows each read, to push whatever the read merged into the
                    // notebook here.
                    (read, unsent) = (false, step == Step::Read);
                    backoff.worked();
                    failure.worked();
                    retry_at = None;
                }
                Err(error) => {
                    if failure.new_failure(&error) {
                        tracing::warn!(%error, "the notes wait for the server");
                    }
                    retry_at = Some(Instant::now() + backoff.wait());
                }
            }
        }
    }

    /// Fetches what the project has gained since this device last read it. If the project is a
    /// different one, or holds less than this device has read, the notebook pushes every unit to
    /// it again.
    async fn read(&mut self) -> network::Result<()> {
        loop {
            let heard = self.heard;
            let page = self
                .network
                .notes_read(heard.map(|heard| (heard.project, heard.sequence)))
                .await?;
            let start_over = page.lost || heard.is_none_or(|heard| heard.project != page.project);
            let (project, sequence, more) = (page.project, page.sequence, page.more);
            self.desk.take(page, start_over).await?;
            self.hear(project, sequence).await?;
            if !more {
                return Ok(());
            }
        }
    }

    /// Pushes each unit that the other devices lack to the project, one at a time. It stops early
    /// when the person starts writing again. When the project has no room for more, it tells the
    /// views and stops until the notebook or the project changes.
    async fn write(&mut self) -> network::Result<()> {
        loop {
            let Some(heard) = self.heard else {
                return Ok(());
            };
            if self.desk.writing() {
                return Ok(());
            }
            let Some(push) = self.desk.work(Notes::push).await? else {
                self.desk.full(false).await?;
                return Ok(());
            };
            let written = self
                .network
                .notes_write(heard.project, &push.unit, push.expected, &push.bytes)
                .await;
            match written {
                Ok(NoteWrite::Taken(sequence)) => {
                    let version = push.expected + 1;
                    self.desk.work(move |notes| notes.pushed(version)).await?;
                    if sequence == heard.sequence + 1 {
                        self.hear(heard.project, sequence).await?;
                    }
                }
                Ok(NoteWrite::Changed) => {
                    let moved_on = self.read_past(&push).await;
                    self.drop_push(true).await?;
                    if !moved_on? {
                        return Ok(());
                    }
                }
                Ok(NoteWrite::Full) => {
                    self.drop_push(true).await?;
                    self.desk.full(true).await?;
                    return Ok(());
                }
                Ok(NoteWrite::Refused) => self.drop_push(false).await?,
                Ok(NoteWrite::Moved) => {
                    self.drop_push(true).await?;
                    self.read().await?;
                }
                Err(error) => {
                    self.drop_push(true).await?;
                    return Err(error);
                }
            }
        }
    }

    async fn drop_push(&self, again: bool) -> io::Result<()> {
        self.desk.work(move |notes| notes.dropped(again)).await
    }

    /// After a conflict, fetches the version of the unit that the project holds in place of the
    /// one the push expected. It first reads from the cursor and then rereads the whole project,
    /// because the version may be one that this device has already read but no longer has.
    /// Returns `false` if the project gave no other version.
    async fn read_past(&mut self, push: &Push) -> network::Result<bool> {
        self.read().await?;
        if self.moved_on(push).await? {
            return Ok(true);
        }
        self.heard = self.heard.map(|heard| Heard {
            sequence: 0,
            ..heard
        });
        self.read().await?;
        Ok(self.moved_on(push).await?)
    }

    async fn moved_on(&self, push: &Push) -> io::Result<bool> {
        let (unit, expected) = (push.unit.clone(), push.expected);
        self.desk
            .work(move |notes| {
                Ok(notes
                    .versions()
                    .any(|(name, version)| name == unit && version != expected))
            })
            .await
    }

    async fn hear(&mut self, project: Uuid, sequence: u64) -> io::Result<()> {
        let (file, known) = (self.heard_file.clone(), self.heard);
        let heard = self
            .desk
            .work(move |notes| {
                let heard = Heard {
                    project,
                    sequence,
                    units: traded(notes),
                };
                if known != Some(heard) {
                    kodosi_os::fs::write_private(&file, &serde_json::to_vec(&heard)?)?;
                }
                Ok(heard)
            })
            .await?;
        self.heard = Some(heard);
        Ok(())
    }
}

#[cfg(test)]
#[path = "notes_tests.rs"]
mod tests;
