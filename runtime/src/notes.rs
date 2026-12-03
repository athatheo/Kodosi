use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use notes::{Notes, Push, Reach};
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
/// The notebook that no account owns: the device's own.
const LOCAL: &str = "local";
/// The file that names the notebook to open while no account is approved on this device.
const CURRENT: &str = "current";
const QUIET: Duration = Duration::from_millis(1500);
const SAID: usize = 64;

struct Said {
    generation: u64,
    frames: Vec<String>,
}

#[derive(Clone)]
struct Voice {
    saying: mpsc::Sender<Said>,
    generation: u64,
}

impl Voice {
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

#[derive(Default)]
struct Asked {
    changed: Option<Instant>,
    hurry: bool,
    noticed: bool,
    read: bool,
    newest: u64,
}

type Job = Box<dyn FnOnce(&mut Notes) + Send>;

struct Desk {
    jobs: mpsc::UnboundedSender<Job>,
    asked: Mutex<Asked>,
    news: Notify,
    voice: Voice,
    quiet: Duration,
}

/// Where a notebook's thread finds its files.
struct Place {
    root: PathBuf,
    name: String,
    /// A notebook that no account owns any more, whose notes join this one.
    joins: Option<String>,
    /// Ends when the notebook that was open before has put its last writing away.
    before: Option<oneshot::Receiver<()>>,
}

impl Place {
    fn settle(&self) -> io::Result<PathBuf> {
        kodosi_os::fs::create_private_dir(&self.root)?;
        let folder = self.root.join(&self.name);
        kodosi_os::fs::create_private_dir(&folder)?;
        if let Some(joins) = &self.joins
            && self.root.join(joins).is_dir()
        {
            if Notes::take_in(&folder, &self.root.join(joins))? {
                drop(std::fs::remove_file(
                    self.root.join(format!("{joins}.heard.json")),
                ));
            } else {
                tracing::warn!("the notes that this device kept do not fit into this notebook");
            }
        }
        kodosi_os::fs::write_private(&self.root.join(CURRENT), self.name.as_bytes())?;
        Ok(folder)
    }
}

impl Desk {
    fn open(
        place: Place,
        voice: Voice,
        quiet: Duration,
        unopened: Arc<Mutex<Repeats>>,
    ) -> io::Result<(Self, oneshot::Receiver<()>)> {
        let (jobs, mut work) = mpsc::unbounded_channel::<Job>();
        let (alive, ended) = oneshot::channel::<()>();
        let said = voice.clone();
        std::thread::Builder::new()
            .name("notes".to_owned())
            .spawn(move || {
                let _alive = alive;
                let mut place = place;
                if let Some(before) = place.before.take() {
                    drop(before.blocking_recv());
                }
                let opened = place.settle().and_then(|folder| Notes::open(&folder));
                let mut failures = unopened.lock().unwrap_or_else(PoisonError::into_inner);
                let mut notes = match opened {
                    Ok(notes) => notes,
                    Err(error) => {
                        if failures.new_failure(&error) {
                            tracing::warn!(%error, "the notes did not open");
                        }
                        return;
                    }
                };
                failures.worked();
                drop(failures);
                while let Some(job) = work.blocking_recv() {
                    job(&mut notes);
                    said.say(notes.sync());
                }
            })?;
        let desk = Self {
            jobs,
            asked: Mutex::default(),
            news: Notify::new(),
            voice,
            quiet,
        };
        Ok((desk, ended))
    }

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

    fn writing(&self) -> bool {
        let asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        !asked.hurry && asked.changed.is_some_and(|at| at.elapsed() < self.quiet)
    }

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
    name: String,
    desk: Arc<Desk>,
    /// Ends when the notebook's thread has put its last writing away.
    ended: oneshot::Receiver<()>,
    reach: Reach,
    trade: Option<DropGuard>,
}

pub(crate) struct Notebook {
    folder: PathBuf,
    /// The notebook that stays open while no account is approved on this device.
    kept: Option<String>,
    saying: mpsc::Sender<Said>,
    sayings: mpsc::Receiver<Said>,
    generation: u64,
    open: Option<Open>,
    unopened: Arc<Mutex<Repeats>>,
    quiet: Duration,
}

fn named(name: &str) -> bool {
    name == LOCAL || Uuid::parse_str(name).is_ok()
}

/// The notebook that was open last, or the one that was written last when nothing names it.
fn kept(folder: &Path) -> Option<String> {
    let current = std::fs::read_to_string(folder.join(CURRENT)).unwrap_or_default();
    if named(current.trim()) && folder.join(current.trim()).is_dir() {
        return Some(current.trim().to_owned());
    }
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let written = entry.metadata().ok().filter(std::fs::Metadata::is_dir)?;
            named(&name).then_some((written.modified().ok()?, name))
        })
        .max()
        .map(|(_, name)| name)
}

impl Notebook {
    /// A computer has a notebook of its own before any account syncs it. A phone has a notebook
    /// only after an account brought one.
    pub(crate) fn load(data_root: &Path, starts_own: bool) -> Self {
        let folder = data_root.join(FOLDER);
        let kept = kept(&folder).or_else(|| starts_own.then(|| LOCAL.to_owned()));
        let (saying, sayings) = mpsc::channel(SAID);
        Self {
            folder,
            kept,
            saying,
            sayings,
            generation: 0,
            open: None,
            unopened: Arc::new(Mutex::new(Repeats::new())),
            quiet: QUIET,
        }
    }

    /// Opens the notebook of the approved `account` and syncs it, and else keeps the last one open
    /// without sync. The device's own notes join the first account that syncs here. Returns
    /// `true` when the open notebook starts to sync.
    pub(crate) fn follow(
        &mut self,
        account: Option<Uuid>,
        reach: Reach,
        network: &BackendClient,
    ) -> bool {
        self.open.take_if(|open| open.desk.closed());
        let wanted = account
            .map(|user| user.to_string())
            .or_else(|| self.kept.clone());
        if self.open.as_ref().map(|open| &open.name) != wanted.as_ref() {
            let before = self.open.take().map(|open| open.ended);
            self.generation += 1;
            if let Some(name) = wanted {
                let joins = account.map(|_| LOCAL.to_owned());
                self.open(name, joins, before);
            }
        }
        let Some(open) = &mut self.open else {
            return false;
        };
        let syncs = account.filter(|user| open.name == user.to_string());
        let starts = syncs.is_some() && open.trade.is_none();
        if syncs.is_none() && open.trade.is_some() {
            let voice = open.desk.voice.clone();
            open.desk
                .give(move |notes| voice.say(notes.suggest(Vec::new())));
        }
        if syncs.is_some() != open.trade.is_some() {
            open.trade = syncs.map(|user| Trade::start(network, &open.desk, &self.folder, user));
        }
        let reach = if open.name == LOCAL {
            Reach::Here
        } else {
            reach
        };
        if open.reach != reach {
            open.reach = reach;
            open.desk.give(move |notes| notes.reach(reach));
            if reach == Reach::Synced {
                // The connection is back: what waited goes out now, not after the wait of the last failure.
                open.desk.ask(|asked| asked.noticed = true);
            }
        }
        starts
    }

    /// The open notebook of an `account` that is deleted becomes the device's own, which the next
    /// account takes. Returns `true` if it was open.
    pub(crate) fn orphan(&mut self, account: Uuid) -> bool {
        let Some(open) = self.open.take_if(|open| open.name == account.to_string()) else {
            return false;
        };
        self.generation += 1;
        self.open(LOCAL.to_owned(), Some(open.name), Some(open.ended));
        true
    }

    fn open(&mut self, name: String, joins: Option<String>, before: Option<oneshot::Receiver<()>>) {
        let voice = Voice {
            saying: self.saying.clone(),
            generation: self.generation,
        };
        let place = Place {
            root: self.folder.clone(),
            name: name.clone(),
            joins,
            before,
        };
        match Desk::open(place, voice, self.quiet, Arc::clone(&self.unopened)) {
            Ok((desk, ended)) => {
                self.kept = Some(name.clone());
                self.open = Some(Open {
                    name,
                    desk: Arc::new(desk),
                    ended,
                    reach: Reach::default(),
                    trade: None,
                });
            }
            Err(error) => tracing::warn!(%error, "the notes did not open"),
        }
    }

    /// Names the open notebook for the apps: a page writes only into the notebook that it opened.
    pub(crate) fn state(&self) -> Option<u64> {
        self.open.as_ref().map(|_| self.generation)
    }

    pub(crate) fn frame(&self, notebook: u64, frame: &str) {
        let Some(open) = self.open.as_ref().filter(|_| notebook == self.generation) else {
            return;
        };
        let (frame, desk) = (frame.to_owned(), Arc::clone(&open.desk));
        open.desk.give(move |notes| match notes.frame(&frame) {
            Ok(answer) => {
                // Before the views hear of the change, so that whatever they ask next comes after it.
                if answer.changed {
                    desk.ask(|asked| asked.changed = Some(Instant::now()));
                }
                desk.voice.say(answer.frames);
            }
            Err(error) => tracing::warn!(%error, "the notes did not keep what a view sent"),
        });
    }

    /// The names of the account's projects, for the notebook that syncs with that account.
    pub(crate) fn suggest(&self, names: Vec<String>) {
        if let Some(open) = self.open.as_ref().filter(|open| open.trade.is_some()) {
            let voice = open.desk.voice.clone();
            open.desk.give(move |notes| voice.say(notes.suggest(names)));
        }
    }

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

    pub(crate) fn hurry(&self) {
        if let Some(open) = &self.open {
            open.desk.ask(|asked| asked.hurry = true);
        }
    }

    pub(crate) async fn said(&mut self) -> Vec<String> {
        while let Some(said) = self.sayings.recv().await {
            if said.generation == self.generation {
                return said.frames;
            }
        }
        std::future::pending().await
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Heard {
    project: Uuid,
    sequence: u64,
    units: usize,
}

impl Heard {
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

fn traded(notes: &Notes) -> usize {
    notes.versions().filter(|(_, version)| *version > 0).count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Read,
    Write,
}

struct Trade {
    network: BackendClient,
    account: Uuid,
    desk: Arc<Desk>,
    heard_file: PathBuf,
    heard: Option<Heard>,
}

impl Trade {
    fn start(network: &BackendClient, desk: &Arc<Desk>, root: &Path, account: Uuid) -> DropGuard {
        let trade = Self {
            network: network.clone(),
            account,
            heard_file: root.join(format!("{account}.heard.json")),
            heard: None,
            desk: Arc::clone(desk),
        };
        let closed = CancellationToken::new();
        let ended = closed.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = ended.cancelled() => {}
                () = trade.run() => {}
            }
        });
        closed.drop_guard()
    }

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

    async fn read(&mut self) -> network::Result<()> {
        loop {
            let heard = self.heard;
            let page = self
                .network
                .notes_read(
                    self.account,
                    heard.map(|heard| (heard.project, heard.sequence)),
                )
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

    async fn write(&mut self) -> network::Result<()> {
        loop {
            let Some(heard) = self.heard else {
                return Ok(());
            };
            let desk = Arc::clone(&self.desk);
            // Asked on the notebook's thread, so that an edit handed to it before counts as writing.
            let next = self
                .desk
                .work(move |notes| {
                    if desk.writing() {
                        Ok(None)
                    } else {
                        notes.push().map(Some)
                    }
                })
                .await?;
            let Some(next) = next else {
                return Ok(());
            };
            let Some(push) = next else {
                self.desk.full(false).await?;
                return Ok(());
            };
            let written = self
                .network
                .notes_write(
                    self.account,
                    heard.project,
                    &push.unit,
                    push.expected,
                    &push.bytes,
                )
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
