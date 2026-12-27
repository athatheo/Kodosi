use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use bytes::Bytes;
use tokio::sync::Notify;

use crate::{
    FrameKind, detail,
    viewer::{FRAME, Frame},
};

const MOST: usize = 3;
/// Tiles on their way hold up the next picture for a twentieth of a second at most.
const TILES_PER_SECOND: u32 = 20;
const MOST_TILES_AHEAD: usize = 64 * 1024;
/// Then the receipt of a tile is lost.
const RECEIPT_LIMIT: Duration = Duration::from_secs(2);
const SMALL: usize = 2048;

/// Pictures queued for one viewer. Clear them on lock or tab switch to avoid delaying the next
/// pictures.
#[derive(Default)]
pub struct Pictures {
    queue: Mutex<Queue>,
    /// Something new waits for the viewer.
    pub ready: Notify,
}

/// Whether the viewer has every part of the exact picture.
#[derive(Default, PartialEq)]
enum Detail {
    #[default]
    Whole,
    Missed,
    /// It missed parts again after a repair, so another would not help.
    Repaired,
}

#[derive(Default)]
struct Queue {
    video: VecDeque<Bytes>,
    tiles: VecDeque<detail::Update>,
    detail: Detail,
    /// The tiles without a receipt.
    ahead: VecDeque<Ahead>,
    /// So many bytes of tiles may be on their way. One tile always may.
    room: usize,
}

struct Ahead {
    receipt: [u32; 2],
    bytes: usize,
    at: Instant,
}

impl Queue {
    fn take(&mut self, now: Instant) -> Option<Bytes> {
        if let Some(frame) = self.video.pop_front() {
            return Some(frame);
        }
        let next = self.tiles.front()?.bytes().len();
        if self
            .ahead
            .front()
            .is_some_and(|sent| now.saturating_duration_since(sent.at) >= RECEIPT_LIMIT)
        {
            self.ahead.clear();
        }
        let ahead: usize = self.ahead.iter().map(|sent| sent.bytes).sum();
        if ahead > 0 && ahead + next > self.room {
            return None;
        }
        let tile = self.tiles.pop_front()?;
        self.ahead.push_back(Ahead {
            receipt: tile.receipt()?,
            bytes: next,
            at: now,
        });
        Some(tile.bytes().clone())
    }

    fn push(&mut self, message: Bytes) -> bool {
        if message.first() == Some(&detail::MESSAGE) {
            return self.push_tile(message);
        }
        if self.video.len() >= MOST {
            return false;
        }
        if message.first() == Some(&FRAME)
            && (!self.tiles.is_empty() || self.detail != Detail::Whole)
        {
            self.follow(Frame::decode(&message));
        }
        self.video.push_back(message);
        true
    }

    fn push_tile(&mut self, message: Bytes) -> bool {
        let waiting: usize = self.tiles.iter().map(|tile| tile.bytes().len()).sum();
        if self.tiles.len() >= detail::MAX_TILES || waiting + message.len() > detail::MAX_REFRESH {
            if self.detail == Detail::Whole {
                self.detail = Detail::Missed;
            }
            return false;
        }
        let Some(tile) = detail::Update::decode(message).filter(detail::Update::is_tile) else {
            return false;
        };
        let large = |tile: &detail::Update| tile.bytes().len() > SMALL;
        match self.tiles.iter().position(large) {
            Some(index) if !large(&tile) => self.tiles.insert(index, tile),
            _ => self.tiles.push_back(tile),
        }
        true
    }

    /// Tiles of what a new picture shows otherwise are of no use any more.
    fn follow(&mut self, frame: Option<Frame>) {
        let delta = frame
            .as_ref()
            .is_none_or(|frame| frame.picture.kind == FrameKind::Delta);
        let changes = frame.and_then(|frame| frame.picture.detail);
        if !delta {
            if self.detail == Detail::Missed {
                self.detail = Detail::Repaired;
            }
        } else if changes.as_ref().is_some_and(|update| {
            update.is_reset() || self.detail == Detail::Repaired && update.changes_pixels()
        }) {
            self.detail = Detail::Whole;
        }
        self.tiles
            .retain(|tile| changes.as_ref().is_some_and(|update| update.keeps(tile)));
    }
}

impl Pictures {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn retire(&self) {
        *self.queue() = Queue::default();
    }

    pub fn queued(&self) -> usize {
        self.queue().video.len()
    }

    pub(crate) fn is_full(&self) -> bool {
        self.queued() >= MOST
    }

    /// Parts of the exact picture had no room, and the viewer has taken the others.
    pub(crate) fn needs_detail(&self, now: Instant) -> bool {
        let queue = self.queue();
        queue.detail == Detail::Missed
            && queue.video.is_empty()
            && queue.tiles.is_empty()
            && queue
                .ahead
                .back()
                .is_none_or(|last| now.saturating_duration_since(last.at) >= RECEIPT_LIMIT)
    }

    pub fn push(&self, message: Bytes) -> bool {
        let taken = self.queue().push(message);
        if taken {
            self.ready.notify_one();
        }
        taken
    }

    /// The viewer has this tile, and its network carries so much.
    pub(crate) fn received(&self, tile: [u32; 2], bitrate: u32) {
        let mut queue = self.queue();
        queue.ahead.retain(|sent| sent.receipt != tile);
        queue.room = MOST_TILES_AHEAD.min((bitrate / 8 / TILES_PER_SECOND) as usize);
        drop(queue);
        self.ready.notify_one();
    }

    pub fn take(&self) -> Option<Bytes> {
        self.queue().take(Instant::now())
    }
}
