use std::time::Duration;

use uuid::Uuid;

use super::{DosiBody, DosiRecord, conversation::clip, outbox::Outbox};
#[cfg(feature = "host")]
use super::{SharedInstructions, SharedMemory};
use crate::network::Backoff;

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
    pub save_memory: Option<SharedMemory>,
}

pub(super) struct Shared {
    pub user: Uuid,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a host writes turns")
    )]
    pub computer: String,
    synced: Option<u64>,
    pub sync_problem: Option<crate::text::Text>,
    heard: u64,
    reading: Reading,
    pub outbox: Outbox,
    #[cfg(feature = "host")]
    instructions: PendingSave<SharedInstructions>,
    #[cfg(feature = "host")]
    memory: PendingSave<SharedMemory>,
    #[cfg(feature = "host")]
    offer: bool,
    backoff: Backoff,
}

impl Shared {
    pub(super) fn new(user: Uuid, computer: String, synced: Option<u64>, outbox: Outbox) -> Self {
        Self {
            user,
            computer,
            synced,
            sync_problem: None,
            heard: 0,
            reading: Reading::Idle,
            outbox,
            #[cfg(feature = "host")]
            instructions: PendingSave::default(),
            #[cfg(feature = "host")]
            memory: PendingSave::default(),
            #[cfg(feature = "host")]
            offer: false,
            backoff: Backoff::new(),
        }
    }

    pub(super) const fn synced(&self) -> Option<u64> {
        self.synced
    }

    pub(super) fn begin_with(
        &mut self,
        id: String,
        record: DosiRecord,
    ) -> crate::Result<Option<DosiRecord>> {
        self.outbox.begin_with(id, fit(record))
    }

    pub(super) fn push(&mut self, record: DosiRecord) -> crate::Result<Option<DosiRecord>> {
        self.outbox.push(fit(record))
    }

    pub(super) fn written(&mut self, sequence: u64) -> Written {
        self.backoff.worked();
        let record = self.outbox.complete(false);
        let follows = self.synced.is_some_and(|synced| synced + 1 == sequence);
        if follows {
            self.synced = Some(sequence);
        }
        self.heard = self.heard.max(sequence);
        let write = self.outbox.next();
        Written {
            settled: record.filter(|_| follows),
            write,
            sync: self.needs_sync().then(|| self.sync()).flatten(),
        }
    }

    fn needs_sync(&self) -> bool {
        self.synced
            .is_none_or(|synced| !self.outbox.writing() && self.heard > synced)
    }

    pub(super) fn hear(&mut self, sequence: Option<u64>) -> Option<u64> {
        let Some(sequence) = sequence else {
            return self.sync();
        };
        self.heard = self.heard.max(sequence);
        self.needs_sync().then(|| self.sync()).flatten()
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
        self.sync_problem = None;
        self.synced = Some(self.synced.unwrap_or_default().max(sequence));
        again
    }

    pub(super) fn sync_failed(&mut self, problem: crate::text::Text) -> bool {
        self.reading = Reading::Wanted;
        if self.synced.is_some() || self.sync_problem.as_ref() == Some(&problem) {
            return false;
        }
        self.sync_problem = Some(problem);
        true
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
    pub(super) fn save_memory(&mut self, memory: SharedMemory) -> Option<SharedMemory> {
        self.memory.save(memory)
    }

    #[cfg(feature = "host")]
    pub(super) fn saved_memory(&mut self, failed: Option<SharedMemory>) -> Option<SharedMemory> {
        self.memory.saved(failed)
    }

    #[cfg(feature = "host")]
    pub(super) const fn saving_memory(&self) -> bool {
        self.memory.saving()
    }

    /// Tells one time, after the server lost the records, that this computer gives it again what
    /// it keeps.
    #[cfg(feature = "host")]
    pub(super) const fn offers(&mut self) -> bool {
        std::mem::replace(&mut self.offer, false)
    }

    pub(super) fn retry(&mut self) -> Again {
        let write = self.outbox.next();
        let wanted =
            self.reading == Reading::Wanted || (self.reading == Reading::Idle && self.needs_sync());
        let sync = wanted.then(|| self.sync()).flatten();
        Again {
            write,
            sync,
            #[cfg(feature = "host")]
            save: self.instructions.next(),
            #[cfg(feature = "host")]
            save_memory: self.memory.next(),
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
        DosiBody::Person { text, attachments } => DosiBody::Person {
            text: clip(&text, TEXT_BYTES),
            attachments,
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
    if let DosiBody::Person { text, .. } = &mut item.body {
        *text = clip(text, TEXT_BYTES);
    }
    DosiRecord::Ask {
        conversation,
        computer,
        context: context.map(|context| clip(&context, TOOL_BYTES)),
        spoken,
        item,
    }
}
