//! The views of a terminal, and what each of them still has to get.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use bytes::Bytes;
use futures_util::{StreamExt as _, stream::FuturesUnordered};
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Checkpoint, Resize};
use crate::{Error, Result};

pub(super) const DATA_CAPACITY: usize = 512;
pub(super) const DATA_BYTES: usize = 2 * 1024 * 1024;
const CONTROL_CAPACITY: usize = 16;
const MAX_SUBSCRIBERS: usize = 32;
const MAX_PENDING_RESIZES: usize = 32;
pub(super) const MAX_RAW_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct DataFrame {
    pub sequence: u64,
    pub bytes: Bytes,
}

#[derive(Debug, Clone)]
pub enum ControlFrame {
    Resize(Resize),
    Snapshot {
        checkpoint: Checkpoint,
        next_sequence: u64,
    },
    Closed {
        reason: crate::text::Text,
        final_sequence: u64,
    },
}

#[derive(Debug)]
pub enum Frame {
    Data(DataFrame),
    Control(ControlFrame),
}

/// What a view and its session both hold.
#[derive(Debug, Clone)]
struct Seat {
    lifetime: CancellationToken,
    /// The view gets no output before it has the whole screen again.
    behind: Arc<AtomicBool>,
    stirred: Arc<Notify>,
}

/// One view of a session. Releasing it removes the subscription.
#[derive(Debug)]
pub struct Subscription {
    pub connection_id: Uuid,
    pub incarnation_id: Uuid,
    pub checkpoint: Checkpoint,
    pub next_sequence: u64,
    pub data: mpsc::Receiver<DataFrame>,
    pub control: mpsc::Receiver<ControlFrame>,
    seat: Seat,
    resizes: VecDeque<Resize>,
    closing: Option<(crate::text::Text, u64)>,
}

impl Subscription {
    pub async fn recv(&mut self) -> Result<Option<Frame>> {
        loop {
            if let Some(frame) = self.ready()? {
                return Ok(Some(frame));
            }
            tokio::select! {
                biased;
                control = self.control.recv(), if self.closing.is_none() => match control {
                    Some(ControlFrame::Resize(resize)) => {
                        let last = self.resizes.back().map_or(0, |last| last.at_sequence);
                        if self.resizes.len() >= MAX_PENDING_RESIZES || last > resize.at_sequence {
                            return Err(invalid("terminal resize queue exceeded its ordering bound"));
                        }
                        self.resizes.push_back(resize);
                    }
                    Some(ControlFrame::Snapshot { checkpoint, next_sequence }) => {
                        if next_sequence < self.next_sequence {
                            return Err(invalid("terminal snapshot regressed"));
                        }
                        self.next_sequence = next_sequence;
                        self.resizes.clear();
                        return Ok(Some(Frame::Control(ControlFrame::Snapshot {
                            checkpoint,
                            next_sequence,
                        })));
                    }
                    Some(ControlFrame::Closed { reason, final_sequence }) => {
                        self.closing = Some((reason, final_sequence));
                    }
                    None => return Ok(None),
                },
                data = self.data.recv() => match data {
                    Some(frame) if frame.sequence < self.next_sequence => {}
                    Some(frame) if frame.sequence == self.next_sequence => {
                        self.next_sequence = self
                            .next_sequence
                            .checked_add(1)
                            .ok_or_else(|| invalid("terminal output sequence exhausted"))?;
                        return Ok(Some(Frame::Data(frame)));
                    }
                    Some(_) => return Err(invalid("terminal output needs a fresh snapshot")),
                    None => {
                        return Ok(self.closing.take().map(|(reason, final_sequence)| {
                            Frame::Control(ControlFrame::Closed {
                                reason: text!("{reason} Some output is missing.", reason = reason),
                                final_sequence,
                            })
                        }));
                    }
                },
            }
        }
    }

    fn ready(&mut self) -> Result<Option<Frame>> {
        let next = self.next_sequence;
        if let Some(resize) = self
            .resizes
            .pop_front_if(|resize| resize.at_sequence <= next)
        {
            if resize.at_sequence != next {
                return Err(invalid("terminal resize arrived out of order"));
            }
            return Ok(Some(Frame::Control(ControlFrame::Resize(resize))));
        }
        match self.closing.take_if(|(_, last)| *last <= next) {
            Some((_, last)) if last < next => Err(invalid("terminal close boundary regressed")),
            Some((reason, final_sequence)) => Ok(Some(Frame::Control(ControlFrame::Closed {
                reason,
                final_sequence,
            }))),
            None => Ok(None),
        }
    }

    /// Something new shows the view, so it needs the whole screen after the output it already has.
    pub fn start_over(&self) {
        self.seat.behind.store(true, Ordering::Release);
        self.seat.stirred.notify_one();
    }
}

fn invalid(reason: &str) -> Error {
    Error::Invalid(reason.to_owned())
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.seat.lifetime.cancel();
        self.seat.stirred.notify_one();
    }
}

struct Subscriber {
    data: mpsc::Sender<DataFrame>,
    unread: VecDeque<usize>,
    unread_bytes: usize,
    control: mpsc::Sender<ControlFrame>,
    seat: Seat,
}

impl Subscriber {
    fn remaining_bytes(&mut self) -> usize {
        let waiting = self.data.max_capacity() - self.data.capacity();
        while self.unread.len() > waiting
            && let Some(read) = self.unread.pop_front()
        {
            self.unread_bytes -= read;
        }
        DATA_BYTES - self.unread_bytes
    }

    fn send(&mut self, frame: &DataFrame) -> bool {
        let size = frame.bytes.len();
        if size > MAX_RAW_BYTES
            || size > self.remaining_bytes()
            || self.data.try_send(frame.clone()).is_err()
        {
            return false;
        }
        self.unread.push_back(size);
        self.unread_bytes += size;
        true
    }

    fn behind(&self) -> bool {
        self.seat.behind.load(Ordering::Acquire)
    }

    fn fall_behind(&self) {
        self.seat.behind.store(true, Ordering::Release);
    }

    fn is_active(&self) -> bool {
        !self.seat.lifetime.is_cancelled() && !self.data.is_closed() && !self.control.is_closed()
    }

    fn caught_up(&self) -> bool {
        self.behind()
            && self.is_active()
            && self.data.capacity() == self.data.max_capacity()
            && self.control.capacity() > 1
    }

    fn reading_behind(&self) -> bool {
        self.behind()
            && self.is_active()
            && (self.data.capacity() < self.data.max_capacity() || self.control.capacity() <= 1)
    }

    fn deliver(&mut self, frame: ControlFrame) -> bool {
        if self.control.capacity() <= 1 {
            self.fall_behind();
            return !self.control.is_closed();
        }
        // Clear the flag first to ensure a concurrent restart gets another frame.
        if matches!(frame, ControlFrame::Snapshot { .. }) {
            self.seat.behind.store(false, Ordering::Release);
        }
        self.control.try_send(frame).is_ok()
    }
}

impl Drop for Subscriber {
    fn drop(&mut self) {
        self.seat.lifetime.cancel();
    }
}

#[derive(Default)]
pub(crate) struct Subscribers {
    entries: HashMap<Uuid, Subscriber>,
    stirred: Arc<Notify>,
}

impl Subscribers {
    pub(crate) fn subscribe(
        &mut self,
        incarnation_id: Uuid,
        checkpoint: Checkpoint,
        next_sequence: u64,
    ) -> Result<Subscription> {
        self.prune();
        if self.entries.len() >= MAX_SUBSCRIBERS {
            return Err(Error::Busy);
        }
        let connection_id = Uuid::now_v7();
        let (data_tx, data) = mpsc::channel(DATA_CAPACITY);
        let (control_tx, control) = mpsc::channel(CONTROL_CAPACITY + 1);
        let seat = Seat {
            lifetime: CancellationToken::new(),
            behind: Arc::default(),
            stirred: Arc::clone(&self.stirred),
        };
        self.entries.insert(
            connection_id,
            Subscriber {
                data: data_tx,
                unread: VecDeque::new(),
                unread_bytes: 0,
                control: control_tx,
                seat: seat.clone(),
            },
        );
        Ok(Subscription {
            connection_id,
            incarnation_id,
            checkpoint,
            next_sequence,
            data,
            control,
            seat,
            resizes: VecDeque::new(),
            closing: None,
        })
    }

    pub(crate) fn authorization(&self, connection_id: Uuid) -> Result<CancellationToken> {
        self.entries
            .get(&connection_id)
            .filter(|entry| entry.is_active())
            .map(|entry| entry.seat.lifetime.clone())
            .ok_or(Error::Stale)
    }

    pub(crate) fn contains(&self, connection_id: Uuid) -> bool {
        self.entries
            .get(&connection_id)
            .is_some_and(Subscriber::is_active)
    }

    /// A view left or starts over.
    pub(crate) async fn stirred(&self) {
        self.stirred.notified().await;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(feature = "host")]
    pub(crate) fn has_active(&self) -> bool {
        self.entries.values().any(Subscriber::is_active)
    }

    pub(crate) fn prune(&mut self) {
        self.entries.retain(|_, entry| entry.is_active());
    }

    pub(crate) fn replay(&mut self, connection: Uuid, frames: &[DataFrame]) -> bool {
        let Some(entry) = self
            .entries
            .get_mut(&connection)
            .filter(|entry| entry.is_active())
        else {
            return false;
        };
        if frames.len() > entry.data.capacity()
            || frames.iter().any(|frame| frame.bytes.len() > MAX_RAW_BYTES)
            || frames.iter().map(|frame| frame.bytes.len()).sum::<usize>() > entry.remaining_bytes()
        {
            return false;
        }
        frames.iter().all(|frame| entry.send(frame))
    }

    pub(crate) fn data(&mut self, frame: &DataFrame) {
        self.entries.retain(|_, entry| {
            if !entry.behind() && !entry.send(frame) {
                entry.fall_behind();
            }
            entry.is_active()
        });
    }

    pub(crate) fn control(&mut self, frame: &ControlFrame) {
        self.entries.retain(|_, entry| {
            if entry.behind() && matches!(frame, ControlFrame::Resize(_)) {
                return entry.is_active();
            }
            entry.is_active() && entry.deliver(frame.clone())
        });
    }

    pub(crate) fn caught_up(&self) -> bool {
        self.entries.values().any(Subscriber::caught_up)
    }

    pub(crate) fn behind(&self) -> bool {
        self.entries
            .values()
            .any(|entry| entry.behind() && entry.is_active())
    }

    pub(crate) fn reading_behind(&self) -> bool {
        self.entries.values().any(Subscriber::reading_behind)
    }

    pub(crate) async fn read_up(&self) {
        let mut reading = self
            .entries
            .values()
            .filter(|entry| entry.reading_behind())
            .map(|entry| async {
                drop(entry.data.reserve_many(entry.data.max_capacity()).await);
                drop(entry.control.reserve_many(2).await);
            })
            .collect::<FuturesUnordered<_>>();
        let _ = reading.next().await;
    }

    pub(crate) fn refresh(&mut self, checkpoint: &Checkpoint, next_sequence: u64) {
        self.entries.retain(|_, entry| {
            if !entry.caught_up() {
                return entry.is_active();
            }
            entry.deliver(ControlFrame::Snapshot {
                checkpoint: checkpoint.clone(),
                next_sequence,
            })
        });
    }

    pub(crate) fn close(&mut self, reason: &crate::text::Text, final_sequence: u64) {
        for (_, entry) in self.entries.drain() {
            drop(entry.control.try_send(ControlFrame::Closed {
                reason: reason.clone(),
                final_sequence,
            }));
        }
    }
}

#[cfg(test)]
mod tests;
