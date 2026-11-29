//! The signed-in person's notebook on this device. Their views read and write it through the
//! runtime, and it syncs its units with the person's other devices through their notes project,
//! so that no computer has to be online.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use notes::{Notes, Push};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Notify, mpsc},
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

/// What the runtime has requested of the [`Trade`] since the trade last checked.
#[derive(Default)]
struct Asked {
    changed: Option<Instant>,
    hurry: bool,
    noticed: bool,
    read: bool,
    newest: u64,
}

/// The state of an open notebook that the runtime and its [`Trade`] share.
struct Desk {
    notes: Mutex<Notes>,
    asked: Mutex<Asked>,
    news: Notify,
}

impl Desk {
    fn notes(&self) -> MutexGuard<'_, Notes> {
        self.notes.lock().unwrap_or_else(PoisonError::into_inner)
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
        !asked.hurry && asked.changed.is_some_and(|at| at.elapsed() < QUIET)
    }

    fn take(&self, page: &NotesPage, start_over: bool) -> io::Result<Vec<String>> {
        let mut notes = self.notes();
        if start_over {
            notes.start_over()?;
        }
        let mut frames = Vec::new();
        for unit in &page.units {
            frames.extend(notes.fetched(&unit.unit, unit.version, &unit.bytes)?);
        }
        drop(notes);
        Ok(frames)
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
    unopened: Repeats,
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
            unopened: Repeats::new(),
        }
    }

    /// Opens the account's notebook and closes the previous account's. Returns `true` if a
    /// different notebook is open now.
    pub(crate) fn account(&mut self, user: Option<Uuid>, network: &BackendClient) -> bool {
        if self.open.as_ref().map(|open| open.user) == user {
            return false;
        }
        self.open = None;
        self.generation += 1;
        let Some(user) = user else {
            return false;
        };
        let folder = self.folder.join(user.to_string());
        let opened = kodosi_os::fs::create_private_dir(&folder).and_then(|()| Notes::open(&folder));
        let notes = match opened {
            Ok(notes) => notes,
            Err(error) => {
                if self.unopened.new_failure(&error) {
                    tracing::warn!(%error, "the notes of this account did not open");
                }
                return false;
            }
        };
        self.unopened.worked();
        let desk = Arc::new(Desk {
            notes: Mutex::new(notes),
            asked: Mutex::default(),
            news: Notify::new(),
        });
        let heard_file = self.folder.join(format!("{user}.heard.json"));
        let trade = Trade {
            network: network.clone(),
            saying: self.saying.clone(),
            generation: self.generation,
            heard: Heard::kept(&heard_file, &desk.notes()),
            heard_file,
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

    /// Passes a view's message to the notebook and returns the notebook's messages for the views.
    pub(crate) fn frame(&self, frame: &str) -> Vec<String> {
        let Some(open) = &self.open else {
            return Vec::new();
        };
        let answered = open.desk.notes().frame(frame);
        match answered {
            Ok(frames) => {
                open.desk.ask(|asked| asked.changed = Some(Instant::now()));
                frames
            }
            Err(error) => {
                tracing::warn!(%error, "the notes did not keep what a view sent");
                Vec::new()
            }
        }
    }

    pub(crate) fn suggest(&self, names: Vec<String>) -> Vec<String> {
        self.open
            .as_ref()
            .map_or_default(|open| open.desk.notes().suggest(names))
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

    /// Waits for the next messages for the views that result from what the other devices wrote.
    /// Messages from a notebook that has since closed are dropped.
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
    saying: mpsc::Sender<Said>,
    generation: u64,
    heard_file: PathBuf,
    heard: Option<Heard>,
}

impl Trade {
    async fn run(mut self) {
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
                quiet_until = changed + QUIET;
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
            let frames = self.desk.take(&page, start_over)?;
            let kept = self.hear(page.project, page.sequence);
            self.say(frames).await;
            kept?;
            if !page.more {
                return Ok(());
            }
        }
    }

    /// Pushes each unit that the other devices lack to the project, one at a time. It stops early
    /// when the person starts writing again. When the project accepts no more, it stops until the
    /// notebook or the project changes.
    async fn write(&mut self) -> network::Result<()> {
        loop {
            let Some(heard) = self.heard else {
                return Ok(());
            };
            if self.desk.writing() {
                return Ok(());
            }
            let Some(push) = self.desk.notes().push()? else {
                return Ok(());
            };
            let written = self
                .network
                .notes_write(heard.project, &push.unit, push.expected, &push.bytes)
                .await;
            match written {
                Ok(NoteWrite::Taken(sequence)) => {
                    self.desk.notes().pushed(push.expected + 1)?;
                    if sequence == heard.sequence + 1 {
                        self.hear(heard.project, sequence)?;
                    }
                }
                Ok(NoteWrite::Changed) => {
                    let moved_on = self.read_past(&push).await;
                    self.desk.notes().dropped(true)?;
                    if !moved_on? {
                        return Ok(());
                    }
                }
                Ok(NoteWrite::Full) => {
                    self.desk.notes().dropped(true)?;
                    return Ok(());
                }
                Ok(NoteWrite::Refused) => self.desk.notes().dropped(false)?,
                Ok(NoteWrite::Moved) => {
                    self.desk.notes().dropped(true)?;
                    self.read().await?;
                }
                Err(error) => {
                    self.desk.notes().dropped(true)?;
                    return Err(error);
                }
            }
        }
    }

    /// After a conflict, fetches the version of the unit that the project holds in place of the
    /// one the push expected. It first reads from the cursor and then rereads the whole project,
    /// because the version may be one that this device has already read but no longer has.
    /// Returns `false` if the project gave no other version.
    async fn read_past(&mut self, push: &Push) -> network::Result<bool> {
        self.read().await?;
        if self.moved_on(push) {
            return Ok(true);
        }
        self.heard = self.heard.map(|heard| Heard {
            sequence: 0,
            ..heard
        });
        self.read().await?;
        Ok(self.moved_on(push))
    }

    fn moved_on(&self, push: &Push) -> bool {
        self.desk
            .notes()
            .versions()
            .any(|(unit, version)| unit == push.unit && version != push.expected)
    }

    fn hear(&mut self, project: Uuid, sequence: u64) -> io::Result<()> {
        let heard = Heard {
            project,
            sequence,
            units: traded(&self.desk.notes()),
        };
        if self.heard != Some(heard) {
            kodosi_os::fs::write_private(&self.heard_file, &serde_json::to_vec(&heard)?)?;
            self.heard = Some(heard);
        }
        Ok(())
    }

    async fn say(&self, frames: Vec<String>) {
        if !frames.is_empty() {
            let said = Said {
                generation: self.generation,
                frames,
            };
            drop(self.saying.send(said).await);
        }
    }
}

#[cfg(test)]
#[path = "notes_tests.rs"]
mod tests;
