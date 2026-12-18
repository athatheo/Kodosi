use std::time::Duration;

use uuid::Uuid;

#[cfg(feature = "host")]
use super::WorkspaceEdit;
use super::{
    DosiBody, DosiRecord, MAX_MESSAGE_BYTES,
    conversation::{MAX_TEXT_BYTES, clip},
    outbox::Outbox,
};
use crate::network::Backoff;

const REASONING_BYTES: usize = 8 * 1024;
const TOOL_BYTES: usize = 4 * 1024;

#[cfg(feature = "host")]
#[derive(Default)]
struct PendingSave {
    saving: bool,
    unsaved: Option<WorkspaceEdit>,
}

#[cfg(feature = "host")]
impl PendingSave {
    fn next(&mut self) -> Option<WorkspaceEdit> {
        if self.saving {
            return None;
        }
        let value = self.unsaved.take()?;
        self.saving = true;
        Some(value)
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
    pub record: Option<DosiRecord>,
    pub follows: bool,
    pub write: Option<DosiRecord>,
    pub sync: Option<u64>,
}

pub(super) struct Again {
    pub write: Option<DosiRecord>,
    pub sync: Option<u64>,
    #[cfg(feature = "host")]
    pub saves: [Option<WorkspaceEdit>; 2],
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
    instructions: PendingSave,
    #[cfg(feature = "host")]
    memory: PendingSave,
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
        let record = self.outbox.complete();
        let follows = self.synced.is_some_and(|synced| synced + 1 == sequence);
        if follows {
            self.synced = Some(sequence);
        }
        self.heard = self.heard.max(sequence);
        let write = self.outbox.next();
        Written {
            record,
            follows,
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
    fn pending(&mut self, edit: &WorkspaceEdit) -> &mut PendingSave {
        match edit {
            WorkspaceEdit::Instructions(_) => &mut self.instructions,
            WorkspaceEdit::Memory(_) => &mut self.memory,
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn save(&mut self, edit: WorkspaceEdit) -> Option<WorkspaceEdit> {
        let pending = self.pending(&edit);
        pending.unsaved = Some(edit);
        pending.next()
    }

    #[cfg(feature = "host")]
    pub(super) fn saved(&mut self, edit: WorkspaceEdit, retry: bool) -> Option<WorkspaceEdit> {
        let pending = self.pending(&edit);
        pending.saving = false;
        if retry {
            pending.unsaved.get_or_insert(edit);
            None
        } else {
            pending.next()
        }
    }

    #[cfg(feature = "host")]
    pub(super) const fn saving_instructions(&self) -> bool {
        self.instructions.saving()
    }

    #[cfg(feature = "host")]
    pub(super) const fn saving_memory(&self) -> bool {
        self.memory.saving()
    }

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
            saves: [self.instructions.next(), self.memory.next()],
        }
    }

    pub(super) fn backoff(&mut self) -> Duration {
        self.backoff.wait()
    }

    pub(super) const fn hurry(&mut self) {
        self.backoff.worked();
    }
}

fn shorten(text: &mut String, limit: usize) {
    if text.len() > limit {
        *text = clip(text, limit);
    }
}

fn fit(mut record: DosiRecord) -> DosiRecord {
    let item = match &mut record {
        DosiRecord::Ask { context, item, .. } => {
            if let Some(context) = context {
                shorten(context, TOOL_BYTES);
            }
            item
        }
        DosiRecord::Item { item, .. } => item,
        _ => return record,
    };
    match &mut item.body {
        DosiBody::Person { text, .. } => shorten(text, MAX_MESSAGE_BYTES),
        DosiBody::Text { text, .. } => shorten(text, MAX_TEXT_BYTES),
        DosiBody::Reasoning { text, .. } => shorten(text, REASONING_BYTES),
        DosiBody::Tool { text, output, .. } => {
            for value in [text, output].into_iter().flatten() {
                shorten(value, TOOL_BYTES);
            }
        }
        _ => {}
    }
    record
}

impl DosiRecord {
    pub(super) fn extra_reply_bytes(&self) -> usize {
        if let Self::Item { item, .. } = self
            && let DosiBody::Text { text, .. } = &item.body
        {
            text.len().saturating_sub(MAX_MESSAGE_BYTES)
        } else {
            0
        }
    }

    pub(crate) fn shorten_reply(&mut self) -> bool {
        let Self::Item { item, .. } = self else {
            return false;
        };
        let DosiBody::Text { text, .. } = &mut item.body else {
            return false;
        };
        let before = text.len();
        shorten(text, MAX_MESSAGE_BYTES);
        text.len() < before
    }
}
