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

impl Desk {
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

    pub(crate) fn account(&mut self, user: Option<Uuid>, network: &BackendClient) -> bool {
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

    pub(crate) fn frame(&self, frame: &str) {
        let Some(open) = &self.open else {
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

    pub(crate) fn suggest(&self, names: Vec<String>) {
        if let Some(open) = &self.open {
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
