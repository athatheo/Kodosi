use std::{
    collections::VecDeque,
    io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{DosiEntry, DosiLog, DosiRecord, conversation};
#[cfg(feature = "host")]
use crate::agents::{Agent, AgentChoice};

#[cfg(feature = "host")]
const STATE: &str = "state.json";
const LOG: &str = "log.jsonl";
const SHARED: &str = "shared";
#[cfg(feature = "host")]
const INSTRUCTIONS: &str = "instructions.md";
#[cfg(feature = "host")]
const MEMORY: &str = "memory.md";
const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;
const KEEP_LOG_BYTES: u64 = MAX_LOG_BYTES / 2;
const MAX_MARKS: usize = 1024;
const MAX_HELD_MARKS: usize = 4 * MAX_MARKS;
const MAX_MARKS_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Marks {
    floor: Option<String>,
    settled: Done,
    withdrawn: VecDeque<String>,
    answered: Done,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Done {
    kept: VecDeque<String>,
    through: Option<String>,
}

impl Done {
    fn has(&self, id: &str) -> bool {
        self.through.as_deref().is_some_and(|through| id <= through)
            || self.kept.iter().any(|kept| kept == id)
    }

    fn add(&mut self, id: &str) -> bool {
        if self.has(id) {
            return false;
        }
        self.kept.push_back(id.to_owned());
        true
    }

    fn trim(&mut self, waiting: Option<&str>) {
        let held = |kept: &str| waiting.is_some_and(|waiting| kept >= waiting);
        while self.kept.len() > MAX_MARKS {
            if self.kept.len() <= MAX_HELD_MARKS
                && self.kept.front().is_some_and(|front| held(front))
            {
                break;
            }
            let Some(oldest) = self.kept.pop_front() else {
                break;
            };
            let past = conversation::time_of(&oldest).is_some_and(|at| at <= conversation::now());
            if past
                && !held(&oldest)
                && self
                    .through
                    .as_deref()
                    .is_none_or(|through| oldest.as_str() > through)
            {
                self.through = Some(oldest);
            }
        }
    }
}

impl Marks {
    pub(super) fn floor(&self) -> Option<&str> {
        self.floor.as_deref()
    }

    pub(super) fn below(&self, conversation: &str) -> bool {
        self.floor
            .as_deref()
            .is_some_and(|floor| conversation < floor)
    }

    pub(super) fn raise(&mut self, conversation: &str) -> bool {
        if self
            .floor
            .as_deref()
            .is_some_and(|floor| floor >= conversation)
        {
            return false;
        }
        self.floor = Some(conversation.to_owned());
        true
    }

    pub(super) fn settled(&self, turn: &str) -> bool {
        self.settled.has(turn)
    }

    pub(super) fn settle(&mut self, turn: &str) -> bool {
        self.settled.add(turn)
    }

    pub(super) fn withdrawn(&self, turn: &str) -> bool {
        self.withdrawn.iter().any(|known| known == turn)
    }

    pub(super) fn withdraw(&mut self, turn: &str) -> bool {
        remember(&mut self.withdrawn, turn)
    }

    pub(super) fn answered(&self, item: &str) -> bool {
        self.answered.has(item)
    }

    pub(super) fn answer(&mut self, item: &str) -> bool {
        self.answered.add(item)
    }

    pub(super) fn trim(&mut self, waiting: Option<&str>) {
        self.settled.trim(waiting);
        self.answered.trim(None);
        self.withdrawn.retain_back(MAX_MARKS);
    }
}

fn remember(known: &mut VecDeque<String>, id: &str) -> bool {
    if known.iter().any(|kept| kept == id) {
        return false;
    }
    known.push_back(id.to_owned());
    true
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct TurnTime {
    pub began: i64,
    pub active: i64,
}

#[cfg(feature = "host")]
impl TurnTime {
    pub(super) fn began(at: i64) -> Self {
        Self {
            began: at,
            active: at,
        }
    }

    pub(super) fn expired(self, now: i64) -> bool {
        use time::{OffsetDateTime, UtcOffset};

        let day = |at_ms: i64| {
            let secs = at_ms.div_euclid(1000);
            let offset =
                UtcOffset::from_whole_seconds(kodosi_os::clock::utc_offset_at(secs)?).ok()?;
            let local = OffsetDateTime::from_unix_timestamp(secs)
                .ok()?
                .to_offset(offset);
            let date = local.date();
            if local.hour() < 4 {
                date.previous_day()
            } else {
                Some(date)
            }
        };
        now.saturating_sub(self.active) >= 8 * 60 * 60 * 1000
            || day(self.began)
                .zip(day(now))
                .is_some_and(|(then, today)| then < today)
    }
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProviderConversation {
    pub conversation: String,
    pub agent: Agent,
    pub account: String,
    pub native_conversation_id: Option<String>,
    pub seen: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_turn: Option<TurnTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Saved {
    pub setup: AgentChoice,
    pub conversations: Vec<ProviderConversation>,
    pub on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirrored_soul: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirrored_memory: Option<String>,
}

#[cfg(feature = "host")]
impl Saved {
    pub(super) fn last_turn(&mut self, conversation: &str) -> Option<&mut TurnTime> {
        self.conversations
            .iter_mut()
            .filter(|s| s.conversation == conversation)
            .filter_map(|s| s.last_turn.as_mut())
            .max_by_key(|t| (t.began, t.active))
    }
}

#[cfg(feature = "host")]
impl Default for Saved {
    fn default() -> Self {
        Self {
            setup: AgentChoice::default(),
            conversations: Vec::new(),
            on: true,
            mirrored_soul: None,
            mirrored_memory: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Book {
    Local,
    Shared(Uuid),
}

pub(super) struct Store {
    root: PathBuf,
}

// Read from the end so the newest records survive even when the last append
// crossed the limit. The extra byte recognizes a line starting exactly there.
fn log_tail(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(limit + 1);
    if start > 0 {
        file.seek(SeekFrom::Start(start))?;
    }
    let mut reader = BufReader::new(file.take(len - start));
    if len > limit {
        reader.skip_until(b'\n')?;
    }
    let mut bytes = Vec::with_capacity(len.min(limit) as usize);
    reader.read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Store {
    pub(super) fn open(data_root: &Path) -> Self {
        let root = data_root.join("dosi");
        for folder in [root.clone(), root.join(SHARED)] {
            if let Err(error) = kodosi_os::fs::create_private_dir(&folder) {
                tracing::warn!(%error, "Dosi's storage was not made");
            }
        }
        Self { root }
    }

    #[cfg(feature = "host")]
    pub(super) fn load(&self) -> Saved {
        std::fs::read(self.root.join(STATE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    #[cfg(feature = "host")]
    pub(super) fn save(&self, saved: &Saved) {
        let written = serde_json::to_vec(saved)
            .map_err(std::io::Error::from)
            .and_then(|bytes| kodosi_os::fs::write_private(&self.root.join(STATE), &bytes));
        if let Err(error) = written {
            tracing::warn!(%error, "Dosi's state was not saved");
        }
    }

    pub(super) fn outbox(&self, user: Uuid, device: &str) -> super::outbox::Outbox {
        let device = crate::hex::hex(device.as_bytes());
        let path = self
            .root
            .join(SHARED)
            .join(format!("{user}.{device}.outbox.json"));
        super::outbox::Outbox::open(path)
    }

    fn marks_path(&self, user: Uuid) -> PathBuf {
        self.root.join(SHARED).join(format!("{user}.marks.json"))
    }

    pub(super) fn marks(&self, user: Uuid) -> Marks {
        let mut bytes = Vec::new();
        std::fs::File::open(self.marks_path(user))
            .and_then(|file| file.take(MAX_MARKS_BYTES).read_to_end(&mut bytes))
            .ok()
            .and_then(|_| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(super) fn set_marks(&self, user: Uuid, marks: &Marks) {
        let written = serde_json::to_vec(marks)
            .map_err(std::io::Error::from)
            .and_then(|bytes| kodosi_os::fs::write_private(&self.marks_path(user), &bytes));
        if let Err(error) = written {
            tracing::warn!(%error, "Dosi's marks of the conversation were not saved");
        }
    }

    fn path(&self, book: Book) -> PathBuf {
        match book {
            Book::Local => self.root.join(LOG),
            Book::Shared(user) => self.root.join(SHARED).join(format!("{user}.jsonl")),
        }
    }

    pub(super) fn log(&self, book: Book) -> DosiLog {
        let Ok(bytes) = log_tail(&self.path(book), MAX_LOG_BYTES) else {
            return DosiLog::default();
        };
        let entries = bytes
            .split_inclusive(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<DosiEntry>(line).ok())
            .collect::<Vec<_>>();
        DosiLog {
            sequence: entries.last().map_or(0, |entry| entry.sequence),
            entries,
            ..DosiLog::default()
        }
    }

    pub(super) fn append(&self, book: Book, entries: &[DosiEntry]) {
        if entries.is_empty() {
            return;
        }
        let path = self.path(book);
        let mut bytes = Vec::new();
        for entry in entries {
            if let Err(error) = serde_json::to_writer(&mut bytes, entry) {
                tracing::warn!(%error, "Dosi's conversation was not saved");
                return;
            }
            bytes.push(b'\n');
        }
        let appended = kodosi_os::fs::append_private(&path).and_then(|mut file| {
            file.write_all(&bytes)?;
            file.metadata()
        });
        let metadata = match appended {
            Ok(metadata) => metadata,
            Err(error) => {
                tracing::warn!(%error, "Dosi's conversation was not saved");
                return;
            }
        };
        if metadata.len() > MAX_LOG_BYTES
            && let Err(error) = Self::compact(&path)
        {
            tracing::warn!(%error, "Dosi's conversation was not compacted");
        }
    }

    fn compact(path: &Path) -> io::Result<()> {
        let bytes = log_tail(path, KEEP_LOG_BYTES)?;
        let mut kept = 0;
        for line in bytes
            .split_inclusive(|byte| *byte == b'\n')
            .rev()
            .take(conversation::MAX_ITEMS * 2)
        {
            kept += line.len();
            if let Ok(entry) = serde_json::from_slice::<DosiEntry>(line)
                && matches!(entry.record, DosiRecord::Begin { .. })
            {
                break;
            }
        }
        if kept == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        kodosi_os::fs::write_private(path, &bytes[bytes.len() - kept..])
    }

    pub(super) fn clear(&self, book: Book) {
        if let Err(error) = kodosi_os::fs::write_private(&self.path(book), &[]) {
            tracing::warn!(%error, "Dosi's saved conversation was not cleared");
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn instructions(&self) -> Option<String> {
        std::fs::read_to_string(self.root.join(INSTRUCTIONS))
            .ok()
            .filter(|text| !text.trim().is_empty())
    }

    #[cfg(feature = "host")]
    pub(super) fn set_instructions(&self, text: Option<&str>) -> std::io::Result<()> {
        write_optional(&self.root.join(INSTRUCTIONS), text)
    }

    #[cfg(feature = "host")]
    fn memory_path(&self, book: Book) -> PathBuf {
        match book {
            Book::Local => self.root.join(MEMORY),
            Book::Shared(user) => self.root.join(SHARED).join(format!("{user}.{MEMORY}")),
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn memory(&self, book: Book) -> Option<String> {
        std::fs::read_to_string(self.memory_path(book))
            .ok()
            .filter(|text| !text.trim().is_empty())
    }

    #[cfg(feature = "host")]
    pub(super) fn set_memory(&self, book: Book, text: Option<&str>) -> std::io::Result<()> {
        write_optional(&self.memory_path(book), text)
    }
}

#[cfg(feature = "host")]
fn write_optional(path: &Path, text: Option<&str>) -> std::io::Result<()> {
    if let Some(text) = text {
        return kodosi_os::fs::write_private(path, text.as_bytes());
    }
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
