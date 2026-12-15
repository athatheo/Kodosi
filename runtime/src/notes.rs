use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use notes::{Answer, Notes, Push, Reach};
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
const LOCAL: &str = "local";
const CURRENT: &str = "current";
#[cfg(not(test))]
const QUIET: Duration = Duration::from_millis(1500);
#[cfg(test)]
const QUIET: Duration = Duration::from_millis(25);
const SYNC_WITHIN: Duration = Duration::from_secs(10);
const SAID: usize = 64;

struct Said {
    generation: u64,
    answer: Answer,
}

#[derive(Clone)]
struct Voice {
    saying: mpsc::Sender<Said>,
    generation: u64,
}

impl Voice {
    fn say(&self, frames: Vec<String>) {
        self.answer(Answer {
            frames,
            ..Answer::default()
        });
    }

    fn answer(&self, answer: Answer) {
        if !answer.frames.is_empty() || answer.artwork.is_some() {
            let said = Said {
                generation: self.generation,
                answer,
            };
            drop(self.saying.blocking_send(said));
        }
    }
}

#[derive(Default)]
struct Asked {
    edits: Option<EditWindow>,
    hurry: bool,
    noticed: bool,
    read: bool,
    newest: u64,
}

#[derive(Clone, Copy)]
struct EditWindow {
    by: Instant,
    due: Instant,
}

impl Asked {
    fn edited(&mut self, now: Instant, quiet: Duration) {
        let by = self
            .edits
            .map_or_else(|| now + SYNC_WITHIN, |edits| edits.by);
        self.edits = Some(EditWindow {
            by,
            due: (now + quiet).min(by),
        });
    }
}

type Job = Box<dyn FnOnce(&mut Notes) + Send>;

struct Desk {
    jobs: mpsc::UnboundedSender<Job>,
    asked: Mutex<Asked>,
    news: Notify,
    voice: Voice,
    quiet: Duration,
    unkept: Mutex<Repeats>,
}

struct Place {
    root: PathBuf,
    name: String,
    joins: Option<String>,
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
            Notes::take_in(&folder, &self.root.join(joins))?;
            drop(std::fs::remove_file(
                self.root.join(format!("{joins}.heard.json")),
            ));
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
                let unreadable = notes.unreadable();
                if unreadable > 0 {
                    tracing::warn!(
                        unreadable,
                        "some note files could not be read and stay on the disk"
                    );
                }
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
            unkept: Mutex::new(Repeats::new()),
        };
        Ok((desk, ended))
    }

    fn closed(&self) -> bool {
        self.jobs.is_closed()
    }

    fn unkept(&self) -> MutexGuard<'_, Repeats> {
        self.unkept.lock().unwrap_or_else(PoisonError::into_inner)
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
        let mut pending = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let mut asked = std::mem::take(&mut *pending);
        if asked.hurry
            && let Some(edits) = &mut asked.edits
        {
            edits.by = Instant::now();
            edits.due = edits.by;
        }
        // The notebook thread consumes the edit window when it actually offers a write.
        pending.edits = asked.edits;
        asked
    }

    fn writing_at(&self, offered: Instant) -> bool {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        if !asked.hurry && asked.edits.is_some_and(|edits| offered < edits.due) {
            return true;
        }
        asked.edits = None;
        false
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
    ended: oneshot::Receiver<()>,
    reach: Reach,
    trade: Option<DropGuard>,
}

pub(crate) struct Notebook {
    folder: PathBuf,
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

    /// `account` is the account that is signed in, approved or not, and `reach` tells if its
    /// notebook may sync.
    pub(crate) fn follow(&mut self, account: Option<Uuid>, reach: Reach, network: &BackendClient) {
        self.open.take_if(|open| open.desk.closed());
        let syncing = account.filter(|_| matches!(reach, Reach::Synced | Reach::Offline));
        let wanted = match (syncing, account) {
            (Some(user), _) => Some(user.to_string()),
            // An account that may not sync yet writes into no other account's notebook.
            (None, Some(user))
                if self
                    .kept
                    .as_ref()
                    .is_some_and(|kept| kept != LOCAL && *kept != user.to_string()) =>
            {
                Some(user.to_string())
            }
            _ => self.kept.clone(),
        };
        if self.open.as_ref().map(|open| &open.name) != wanted.as_ref() {
            let before = self.open.take().map(|open| open.ended);
            self.generation += 1;
            if let Some(name) = wanted {
                let joins = syncing.map(|_| LOCAL.to_owned());
                self.open(name, joins, before);
            }
        }
        let Some(open) = &mut self.open else {
            return;
        };
        let syncs = syncing.filter(|user| open.name == user.to_string());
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
    }

    /// Returns `true` if the notebook of `account` was open. With no `account`, the saved sign-in
    /// ended before the device learned whose it was: that account's notebook is the open one.
    pub(crate) fn orphan(&mut self, account: Option<Uuid>) -> bool {
        let Some(open) = self.open.take_if(|open| {
            open.name != LOCAL && account.is_none_or(|account| open.name == account.to_string())
        }) else {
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
                    desk.unkept().worked();
                    desk.ask(|asked| asked.edited(Instant::now(), desk.quiet));
                }
                desk.voice.answer(answer);
            }
            Err(error) => {
                if desk.unkept().new_failure(&error) {
                    tracing::warn!(%error, "the notes did not keep what a view sent");
                }
            }
        });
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

    pub(crate) fn shutdown(&mut self) -> impl Future<Output = ()> + use<> {
        self.sayings.close();
        let ended = self.open.take().map(|open| open.ended);
        async move {
            if let Some(ended) = ended {
                drop(ended.await);
            }
        }
    }

    pub(crate) async fn said(&mut self) -> Answer {
        while let Some(said) = self.sayings.recv().await {
            if said.generation == self.generation {
                return said.answer;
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
            .work(move |notes| {
                // A trade that stopped while it wrote left its push without an answer.
                notes.dropped(true)?;
                Ok(Heard::kept(&file, notes))
            })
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
        let mut retry_at: Option<Instant> = None;
        loop {
            if link.in_background() {
                link.until_background(false).await;
                retry_at = None;
            }
            let asked = self.desk.asked();
            unsent |= asked.edits.is_some();
            if asked.noticed {
                unsent = true;
                retry_at = None;
                read |= asked.read || self.heard.is_none_or(|heard| asked.newest > heard.sequence);
            }
            let now = Instant::now();
            let quiet_until = asked.edits.map_or(now, |edits| edits.due);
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
                    if matches!(error, network::Error::UpdateRequired) {
                        self.network.update_required();
                    }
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
            let offered = Instant::now();
            // Asked on the notebook's thread, so that an edit handed to it before counts as writing.
            let next = self
                .desk
                .work(move |notes| {
                    if desk.writing_at(offered) {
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
                Ok(NoteWrite::TooLarge) => self.desk.work(Notes::too_large).await?,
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
