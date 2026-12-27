//! Incoming session screen updates and feedback to the other computer.

use std::time::Duration;

use tokio::time::Instant;

use crate::{
    network::{Result, invalid, terminal_connections::wire::Frame, wire},
    terminal::Checkpoint,
};

const ACKNOWLEDGE_BYTES: u64 = 4 * 1024;
const ACKNOWLEDGE_DELAY: Duration = Duration::from_millis(20);

/// A whole screen that comes in parts.
#[derive(Default)]
pub(super) struct Keyframe {
    packed: Vec<u8>,
    next_sequence: Option<u64>,
}

impl Keyframe {
    pub(super) fn take(
        &mut self,
        next_sequence: u64,
        more: bool,
        part: &[u8],
    ) -> Result<Option<Checkpoint>> {
        if self.next_sequence != Some(next_sequence) {
            self.packed.clear();
            self.next_sequence = Some(next_sequence);
        }
        if self.packed.len() + part.len() > wire::PACKED_SNAPSHOT_LIMIT {
            return Err(invalid("The terminal snapshot exceeds its bound."));
        }
        self.packed.extend_from_slice(part);
        if more {
            return Ok(None);
        }
        self.next_sequence = None;
        wire::snapshot(&std::mem::take(&mut self.packed)).map(Some)
    }
}

/// How much of the screen arrived. The other computer sends as fast as it hears of it.
#[derive(Default)]
pub(super) struct Receipts {
    received: u64,
    told: u64,
    pub(super) due: Option<Instant>,
}

impl Receipts {
    /// Returns the receipt when it goes out at once.
    pub(super) fn got(&mut self, size: u64) -> Option<Frame> {
        self.received += size;
        if self.received - self.told >= ACKNOWLEDGE_BYTES {
            return self.unsent();
        }
        self.due
            .get_or_insert_with(|| Instant::now() + ACKNOWLEDGE_DELAY);
        None
    }

    /// The receipt that the other computer does not have yet.
    pub(super) fn unsent(&mut self) -> Option<Frame> {
        self.due = None;
        (self.received != self.told).then(|| self.receipt())
    }

    pub(super) const fn receipt(&mut self) -> Frame {
        self.due = None;
        self.told = self.received;
        Frame::Ack {
            received: self.received,
        }
    }
}
