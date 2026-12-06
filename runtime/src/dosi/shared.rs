use std::{collections::VecDeque, time::Duration};

use uuid::Uuid;

use super::{DosiBody, DosiRecord, conversation::clip};
#[cfg(feature = "host")]
use super::{SharedInstructions, SharedUser};
use crate::network::Backoff;

const MAX_PENDING: usize = 512;
const TEXT_BYTES: usize = 24 * 1024;
const REASONING_BYTES: usize = 8 * 1024;
const TOOL_BYTES: usize = 4 * 1024;

#[cfg(feature = "host")]
struct PendingSave<T> {
    saving: bool,
    unsaved: Option<T>,
}

#[cfg(feature = "host")]
impl<T> Default for PendingSave<T> {
    fn default() -> Self {
        Self {
            saving: false,
            unsaved: None,
        }
    }
}

#[cfg(feature = "host")]
impl<T> PendingSave<T> {
    fn save(&mut self, value: T) -> Option<T> {
        self.unsaved = Some(value);
        self.next()
    }

    fn next(&mut self) -> Option<T> {
        if self.saving {
            return None;
        }
        let value = self.unsaved.take()?;
        self.saving = true;
        Some(value)
    }

    fn saved(&mut self, failed: Option<T>) -> Option<T> {
        self.saving = false;
        match failed {
            Some(value) => {
                self.unsaved.get_or_insert(value);
                None
            }
            None => self.next(),
        }
    }

    const fn saving(&self) -> bool {
        self.saving || self.unsaved.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    Idle,
    Running,
    Again,
    Wanted,
}

#[cfg(feature = "host")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keeping {
    Idle,
    Running,
    Again,
    Wanted,
}

pub(super) struct Written {
    pub settled: Option<DosiRecord>,
    pub write: Option<DosiRecord>,
    pub sync: Option<u64>,
}

pub(super) struct Again {
    pub write: Option<DosiRecord>,
    pub sync: Option<u64>,
    #[cfg(feature = "host")]
    pub save: Option<SharedInstructions>,
    #[cfg(feature = "host")]
    pub save_user: Option<SharedUser>,
    #[cfg(feature = "host")]
    pub keep: bool,
}

pub(super) struct Shared {
    pub user: Uuid,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a host writes turns")
    )]
    pub computer: String,
    synced: Option<u64>,
    heard: u64,
    reading: Reading,
    writing: bool,
    pending: VecDeque<DosiRecord>,
    #[cfg(feature = "host")]
    instructions: PendingSave<SharedInstructions>,
    #[cfg(feature = "host")]
    user_profile: PendingSave<SharedUser>,
    #[cfg(feature = "host")]
    offer: bool,
    #[cfg(feature = "host")]
    keeping: Keeping,
    backoff: Backoff,
}

impl Shared {
    pub(super) fn new(user: Uuid, computer: String, synced: Option<u64>) -> Self {
        Self {
            user,
            computer,
            synced,
            heard: 0,
            reading: Reading::Idle,
            writing: false,
            pending: VecDeque::new(),
            #[cfg(feature = "host")]
            instructions: PendingSave::default(),
            #[cfg(feature = "host")]
            user_profile: PendingSave::default(),
            #[cfg(feature = "host")]
            offer: false,
            #[cfg(feature = "host")]
            keeping: Keeping::Idle,
            backoff: Backoff::new(),
        }
    }

    pub(super) const fn synced(&self) -> Option<u64> {
        self.synced
    }

    pub(super) fn push(&mut self, record: DosiRecord) -> Option<DosiRecord> {
        if self.pending.len() >= MAX_PENDING {
            tracing::warn!("Dosi has too many records waiting for the server");
            return None;
        }
        self.pending.push_back(fit(record));
        self.next_write()
    }

    fn next_write(&mut self) -> Option<DosiRecord> {
        if self.writing {
            return None;
        }
        let record = self.pending.front().cloned()?;
        self.writing = true;
        Some(record)
    }

    pub(super) fn written(&mut self, sequence: u64) -> Written {
        self.writing = false;
        self.backoff.worked();
        let record = self.pending.pop_front();
        let follows = self.synced.is_some_and(|synced| synced + 1 == sequence);
        if follows {
            self.synced = Some(sequence);
        }
        self.heard = self.heard.max(sequence);
        let write = self.next_write();
        Written {
            settled: record.filter(|_| follows),
            write,
            sync: self.behind().then(|| self.sync()).flatten(),
        }
    }

    fn behind(&self) -> bool {
        !self.writing && self.synced.is_some_and(|synced| self.heard > synced)
    }

    pub(super) fn hear(&mut self, sequence: Option<u64>) -> Option<u64> {
        let Some(sequence) = sequence else {
            return self.sync();
        };
        self.heard = self.heard.max(sequence);
        self.behind().then(|| self.sync()).flatten()
    }

    pub(super) fn write_failed(&mut self, retry: bool) -> Option<DosiRecord> {
        self.writing = false;
        if retry {
            return None;
        }
        self.pending.pop_front();
        self.next_write()
    }

    pub(super) fn sync(&mut self) -> Option<u64> {
        if matches!(self.reading, Reading::Running | Reading::Again) {
            self.reading = Reading::Again;
            return None;
        }
        self.reading = Reading::Running;
        Some(self.synced.unwrap_or_default())
    }

    pub(super) fn synced_to(&mut self, sequence: u64) -> bool {
        let again = self.reading == Reading::Again;
        self.reading = Reading::Idle;
        self.backoff.worked();
        self.synced = Some(self.synced.unwrap_or_default().max(sequence));
        again
    }

    pub(super) const fn sync_failed(&mut self) {
        self.reading = Reading::Wanted;
    }

    pub(super) const fn reset(&mut self) {
        self.synced = None;
        self.reading = Reading::Idle;
        #[cfg(feature = "host")]
        {
            self.offer = true;
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn save(&mut self, instructions: SharedInstructions) -> Option<SharedInstructions> {
        self.instructions.save(instructions)
    }

    #[cfg(feature = "host")]
    pub(super) fn saved(
        &mut self,
        failed: Option<SharedInstructions>,
    ) -> Option<SharedInstructions> {
        self.instructions.saved(failed)
    }

    #[cfg(feature = "host")]
    pub(super) const fn saving(&self) -> bool {
        self.instructions.saving()
    }

    #[cfg(feature = "host")]
    pub(super) fn save_user(&mut self, user: SharedUser) -> Option<SharedUser> {
        self.user_profile.save(user)
    }

    #[cfg(feature = "host")]
    pub(super) fn saved_user(&mut self, failed: Option<SharedUser>) -> Option<SharedUser> {
        self.user_profile.saved(failed)
    }

    #[cfg(feature = "host")]
    pub(super) const fn saving_user(&self) -> bool {
        self.user_profile.saving()
    }

    /// Tells one time, after the server lost the records, that this computer gives it again what
    /// it keeps.
    #[cfg(feature = "host")]
    pub(super) const fn offers(&mut self) -> bool {
        std::mem::replace(&mut self.offer, false)
    }

    /// Tells whether the memory's changes go to the server now. One write is under way at a time,
    /// and a change that comes during it goes with the next.
    #[cfg(feature = "host")]
    pub(super) const fn keep(&mut self) -> bool {
        let starts = matches!(self.keeping, Keeping::Idle | Keeping::Wanted);
        self.keeping = if starts {
            Keeping::Running
        } else {
            Keeping::Again
        };
        starts
    }

    /// The write ended. `waits` tells that it failed and goes again later.
    #[cfg(feature = "host")]
    pub(super) const fn kept(&mut self, waits: bool) -> bool {
        let again = matches!(self.keeping, Keeping::Again);
        self.keeping = if waits {
            Keeping::Wanted
        } else {
            Keeping::Idle
        };
        !waits && again && self.keep()
    }

    pub(super) fn retry(&mut self) -> Again {
        let write = self.next_write();
        let wanted = self.reading == Reading::Wanted
            || (self.reading == Reading::Idle && (self.synced.is_none() || self.behind()));
        let sync = wanted.then(|| self.sync()).flatten();
        Again {
            write,
            sync,
            #[cfg(feature = "host")]
            save: self.instructions.next(),
            #[cfg(feature = "host")]
            save_user: self.user_profile.next(),
            #[cfg(feature = "host")]
            keep: self.keeping == Keeping::Wanted && self.keep(),
        }
    }

    pub(super) fn backoff(&mut self) -> Duration {
        self.backoff.wait()
    }

    pub(super) const fn hurry(&mut self) {
        self.backoff.worked();
    }
}

fn fit(record: DosiRecord) -> DosiRecord {
    let DosiRecord::Item {
        conversation,
        mut item,
    } = record
    else {
        return fit_ask(record);
    };
    item.body = match item.body {
        DosiBody::Person { text } => DosiBody::Person {
            text: clip(&text, TEXT_BYTES),
        },
        DosiBody::Text { text, live } => DosiBody::Text {
            text: clip(&text, TEXT_BYTES),
            live,
        },
        DosiBody::Reasoning {
            text,
            live,
            seconds,
        } => DosiBody::Reasoning {
            text: clip(&text, REASONING_BYTES),
            live,
            seconds,
        },
        DosiBody::Tool {
            action,
            target,
            text,
            status,
            output,
        } => DosiBody::Tool {
            action,
            target,
            text: text.map(|text| clip(&text, TOOL_BYTES)),
            status,
            output: output.map(|output| clip(&output, TOOL_BYTES)),
        },
        body => body,
    };
    DosiRecord::Item { conversation, item }
}

fn fit_ask(record: DosiRecord) -> DosiRecord {
    let DosiRecord::Ask {
        conversation,
        computer,
        context,
        spoken,
        mut item,
    } = record
    else {
        return record;
    };
    if let DosiBody::Person { text } = &item.body {
        item.body = DosiBody::Person {
            text: clip(text, TEXT_BYTES),
        };
    }
    DosiRecord::Ask {
        conversation,
        computer,
        context: context.map(|context| clip(&context, TOOL_BYTES)),
        spoken,
        item,
    }
}
