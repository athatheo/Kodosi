//! The pictures of a pipe on their way to the app, one at a time, and what the app says of them.

use std::collections::VecDeque;

use bytes::Bytes;
use serde_json::{Value, json};
use stream::{detail, viewer};
use tokio::{sync::mpsc, time::Instant};
use uuid::Uuid;

use crate::video::{Arrival, SHOWN_QUEUE, Shown, Took, Viewing};

const MOST_WAITING_ACKS: usize = 64;

pub(super) struct Outlet {
    pub(super) shown: mpsc::Sender<Shown>,
    pub(super) took: mpsc::Receiver<Took>,
}

pub(super) struct Video {
    browser: bool,
    viewing: Viewing,
    outlet: Option<Outlet>,
    stream: Option<mpsc::Sender<Vec<u8>>>,
    waiting: VecDeque<Vec<u8>>,
    at_app: Option<Handed>,
    held: Option<Bytes>,
    tiles: VecDeque<Tile>,
}

struct Tile {
    update: detail::Update,
    deferred: Option<[u32; 2]>,
}

struct Handed {
    id: u32,
    attempt: Option<Uuid>,
    decides: bool,
}

impl Video {
    pub(super) const fn new(browser: bool) -> Self {
        Self {
            browser,
            viewing: Viewing::new(),
            outlet: None,
            stream: None,
            waiting: VecDeque::new(),
            at_app: None,
            held: None,
            tiles: VecDeque::new(),
        }
    }

    pub(super) fn opened(&mut self, stream: Option<mpsc::Sender<Vec<u8>>>) {
        self.viewing.opened(Instant::now());
        self.stream = stream;
        self.waiting.clear();
        self.tiles.clear();
        self.held = None;
    }

    pub(super) fn queue(&mut self, message: Bytes) {
        if message.first() == Some(&viewer::SOUND) {
            if self.browser
                && let Some(outlet) = &self.outlet
                && outlet.shown.max_capacity() - outlet.shown.capacity() < stream::sound::MAX_QUEUED
            {
                drop(outlet.shown.try_send(Shown::Sound(message)));
            }
            return;
        }
        self.held = Some(message);
    }

    fn present(&mut self, message: Bytes, attempt: Option<Uuid>) {
        match message.first() {
            Some(&viewer::JSON) => {
                self.show(Shown::Message(message));
            }
            Some(&viewer::FRAME) => self.frame(message, attempt),
            Some(&detail::MESSAGE) => self.queue_tile(message),
            Some(&viewer::UNCHANGED) => self.unchanged(),
            _ => {}
        }
    }

    fn queue_tile(&mut self, message: Bytes) {
        let Some(update) = detail::Update::decode(message) else {
            return;
        };
        let Some(receipt) = update.receipt() else {
            return;
        };
        let bytes: usize = self
            .tiles
            .iter()
            .map(|tile| tile.update.bytes().len())
            .sum();
        if self.tiles.len() >= detail::MAX_TILES
            || bytes + update.bytes().len() > detail::MAX_REFRESH
        {
            return;
        }
        let deferred = if self.tiles.len() < SHOWN_QUEUE {
            self.receipt(receipt);
            None
        } else {
            Some(receipt)
        };
        self.tiles.push_back(Tile { update, deferred });
    }

    fn receipt(&mut self, tile: [u32; 2]) {
        self.say(&json!({ "type": "detail", "tile": tile }));
    }

    pub(super) fn update_display(&mut self, attempt: Option<Uuid>) -> Option<mpsc::Sender<Shown>> {
        let shown = &self.outlet.as_ref()?.shown;
        if shown.is_closed() {
            self.took(None, None);
            return None;
        }
        if self.at_app.is_none()
            && self.waiting.len() < MOST_WAITING_ACKS
            && let Some(message) = self.held.take()
        {
            // Detail receipts can unblock the host even when the display is full.
            // Only this task writes to the display, so a free slot stays free until show().
            if message.first() != Some(&detail::MESSAGE) && shown.capacity() == 0 {
                self.held = Some(message);
                return Some(shown.clone());
            }
            self.present(message, attempt);
        }
        let shown = &self.outlet.as_ref()?.shown;
        if self.tiles.is_empty() || self.at_app.is_some() {
            return (shown.capacity() == 0).then(|| shown.clone());
        }
        let shown = shown.clone();
        while let Some(index) = self
            .tiles
            .iter()
            .position(|tile| self.viewing.reached(&tile.update))
        {
            let room = match shown.try_reserve() {
                Ok(room) => room,
                Err(mpsc::error::TrySendError::Full(_)) => return Some(shown.clone()),
                Err(mpsc::error::TrySendError::Closed(_)) => return None,
            };
            let tile = self.tiles.remove(index)?;
            if let Some(update) = self.viewing.detail(&tile.update) {
                room.send(Shown::Detail(update));
            }
            if let Some(receipt) = tile.deferred {
                self.receipt(receipt);
            }
        }
        (shown.capacity() == 0).then_some(shown)
    }

    pub(super) fn watched(&mut self, outlet: Outlet) {
        self.at_app = None;
        self.outlet = Some(outlet);
        // FFI can retire the previous outlet before the new decoder is ready.
        if self.viewing.has_received_frame() {
            self.viewing.failed(Instant::now());
            self.ask();
        }
    }

    fn show(&mut self, shown: Shown) -> bool {
        let Some(outlet) = &self.outlet else {
            return false;
        };
        let sent = outlet.shown.try_send(shown).is_ok();
        if !sent {
            self.outlet = None;
            self.retire_tiles();
        }
        sent
    }

    fn frame(&mut self, message: Bytes, attempt: Option<Uuid>) {
        let Some(frame) = viewer::Frame::decode(&message) else {
            return;
        };
        match self
            .viewing
            .arrived(frame.id, frame.picture.kind, Instant::now())
        {
            Arrival::Hand => {
                if self.show(Shown::Frame(message)) {
                    self.viewing.stamped(&frame);
                    self.at_app = Some(Handed {
                        id: frame.id,
                        attempt,
                        decides: true,
                    });
                } else {
                    self.viewing.missed(Instant::now());
                }
            }
            Arrival::Drop { ask } => {
                self.acknowledge(frame.id);
                if ask {
                    self.ask();
                }
            }
        }
    }

    fn unchanged(&mut self) {
        if self.viewing.unchanged(Instant::now()) {
            self.show(Shown::Stale(false));
        }
    }

    pub(super) fn took(&mut self, took: Option<Took>, attempt: Option<Uuid>) {
        let now = Instant::now();
        match took {
            None => {
                self.outlet = None;
                self.retire_tiles();
                if self.at_app.take().is_some() {
                    self.viewing.missed(now);
                }
            }
            Some(Took::Restart) => {
                if let Some(handed) = &mut self.at_app {
                    handed.decides = false;
                }
                self.viewing.failed(now);
                self.ask();
            }
            Some(answer) => {
                let Some(handed) = self
                    .at_app
                    .take()
                    .filter(|handed| handed.attempt == attempt)
                else {
                    return;
                };
                self.acknowledge(handed.id);
                if !handed.decides {
                    return;
                }
                if answer == Took::Taken {
                    self.viewing.taken(now);
                } else {
                    self.viewing.failed(now);
                    self.ask();
                }
            }
        }
    }

    /// The message before is on its way, so another one can come.
    pub(super) const fn takes_more(&self) -> bool {
        self.held.is_none()
    }

    pub(super) fn go_stale(&mut self) {
        self.viewing.went_stale();
        self.show(Shown::Stale(true));
    }

    pub(super) fn stale_due(&self) -> Option<Instant> {
        (self.outlet.is_some() && self.at_app.is_none())
            .then(|| self.viewing.stale_due())
            .flatten()
    }

    fn acknowledge(&mut self, frame: u32) {
        self.say(&json!({ "type": "ack", "frame": frame }));
    }

    fn retire_tiles(&mut self) {
        while let Some(tile) = self.tiles.pop_front() {
            if let Some(receipt) = tile.deferred {
                self.receipt(receipt);
            }
        }
    }

    fn ask(&mut self) {
        self.retire_tiles();
        self.say(&json!({ "type": "keyframe" }));
    }

    fn say(&mut self, message: &Value) {
        let Some(stream) = &self.stream else {
            return;
        };
        let message = viewer::json(message).to_vec();
        if !self.waiting.is_empty() {
            self.waiting.push_back(message);
            return;
        }
        if let Err(mpsc::error::TrySendError::Full(message)) = stream.try_send(message) {
            self.waiting.push_back(message);
        }
    }

    pub(super) fn wants_room(&self) -> Option<mpsc::Sender<Vec<u8>>> {
        self.stream.clone().filter(|_| !self.waiting.is_empty())
    }

    pub(super) fn room(&mut self, permit: Option<mpsc::OwnedPermit<Vec<u8>>>) {
        let (Some(permit), Some(message)) = (permit, self.waiting.pop_front()) else {
            self.waiting.clear();
            return;
        };
        permit.send(message);
        while let (Some(stream), Some(message)) = (&self.stream, self.waiting.pop_front()) {
            if let Err(mpsc::error::TrySendError::Full(message)) = stream.try_send(message) {
                self.waiting.push_front(message);
                return;
            }
        }
    }
}

pub(super) async fn next_took(video: &mut Option<Video>) -> Option<Took> {
    match video.as_mut().and_then(|video| video.outlet.as_mut()) {
        Some(outlet) => outlet.took.recv().await,
        None => std::future::pending().await,
    }
}
