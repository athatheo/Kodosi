use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use bytes::Bytes;

use super::{
    KEY_EVERY,
    speed::{FIRST_BITRATE, Speed},
};
use crate::{Codec, FrameKind, Viewing, pace::crossing, pictures::Pictures, precedes};

const WAITING_MOST: usize = 2 * 1024 * 1024;
const WAITING_DRAINED: usize = 256 * 1024;
/// So long after its time a picture should have been taken, with the way there and back.
const LATE: Duration = Duration::from_millis(750);
/// The same after the shortest way, as long as nobody knows what the link carries and this much waits.
const LATE_AT_FIRST: Duration = Duration::from_millis(100);
const FILLS_A_LINK: usize = 64 * 1024;
/// Who stays in step for this long has a good link again.
const STEADY: Duration = Duration::from_secs(10);
const MOST_FALLS: u32 = 3;
const RETRY_ANCHOR: Duration = Duration::from_millis(500);

/// What a viewer can show next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holds {
    /// Waiting for the first key frame of this run.
    Joining,
    /// It waits for a key frame.
    Nothing,
    /// It waits for a key frame, because the last one did not arrive.
    LostKey,
    /// It has every picture, so it can show the next.
    Stream,
    /// It missed pictures, and an anchor puts it in step again.
    Gap,
}

/// A picture that the viewer has not taken yet.
pub(super) struct Sent {
    id: u32,
    kind: FrameKind,
    bytes: usize,
    /// When it left, if no transport measures the link.
    left: Option<Instant>,
    /// When it should be there, without the way.
    due: Instant,
}

pub(super) struct Seat {
    pub(super) viewing: Viewing,
    pub(super) pictures: Arc<Pictures>,
    pub(super) local: bool,
    /// What the network carries for it, while its transport says so.
    pub(super) named: Option<u32>,
    /// The same while none does.
    pub(super) speed: Speed,
    pub(super) holds: Holds,
    falls: u32,
    /// Until then it gets no key frame that others pay for.
    pub(super) key_after: Option<Instant>,
    pub(super) anchor_after: Option<Instant>,
    sent: VecDeque<Sent>,
    in_step_since: Option<Instant>,
    said_at: Instant,
}

impl Seat {
    pub(super) fn new(
        viewing: Viewing,
        pictures: Arc<Pictures>,
        local: bool,
        now: Instant,
    ) -> Self {
        Self {
            viewing,
            pictures,
            local,
            named: None,
            speed: Speed::new(now),
            holds: Holds::Joining,
            falls: 0,
            key_after: None,
            anchor_after: None,
            sent: VecDeque::new(),
            in_step_since: None,
            said_at: now,
        }
    }

    pub(super) fn start_over(&mut self) {
        self.pictures.retire();
        let (viewing, pictures) = (self.viewing.clone(), Arc::clone(&self.pictures));
        *self = Self {
            named: self.named,
            speed: self.speed,
            ..Self::new(viewing, pictures, self.local, self.said_at)
        };
    }

    /// What the network carries for it. A local viewer needs no network.
    pub(super) fn rate(&self) -> Option<u32> {
        (!self.local).then(|| self.known().unwrap_or(FIRST_BITRATE))
    }

    fn known(&self) -> Option<u32> {
        self.named.or(self.speed.bitrate)
    }

    pub(super) fn deliver(&self, codec: Codec, message: Bytes) -> bool {
        codec.can_deliver(&self.viewing.decoders, &message) && self.pictures.push(message)
    }

    fn waiting(&self) -> usize {
        self.sent.iter().map(|sent| sent.bytes).sum()
    }

    fn overdue(&self, now: Instant) -> Duration {
        let oldest = self.sent.front();
        oldest.map_or(Duration::ZERO, |sent| {
            now.saturating_duration_since(sent.due)
        })
    }

    fn full(&self) -> bool {
        self.waiting() > WAITING_MOST || self.pictures.is_full()
    }

    fn behind(&self, now: Instant) -> bool {
        // A slow link that nobody knows can hold seconds of pictures before the first of them is that late. A few small
        // ones only wait for a link that stood still.
        let unknown = self.known().is_none() && self.waiting() > FILLS_A_LINK;
        let first = self.speed.way().filter(|_| unknown);
        let late = first.map_or(LATE, |way| LATE.min(way + LATE_AT_FIRST));
        self.full() || self.overdue(now) > late
    }

    pub(super) fn keeps_up(&self, now: Instant) -> bool {
        self.waiting() <= WAITING_DRAINED && !self.behind(now)
    }

    /// Everything that was sent was taken.
    pub(super) fn drained(&self) -> bool {
        self.sent.is_empty()
    }

    pub(super) fn falls_often(&self) -> bool {
        self.falls == MOST_FALLS
    }

    pub(super) fn gone(&self, now: Instant) -> bool {
        self.overdue(now) >= super::HOPELESS
    }

    /// An anchor builds on what the viewer has, so a key frame must be there first.
    pub(super) fn can_repair(&self) -> bool {
        matches!(self.holds, Holds::Stream | Holds::Gap)
            && self.sent.iter().all(|sent| sent.kind != FrameKind::Key)
    }

    pub(super) fn takes(&self, kind: FrameKind, now: Instant) -> bool {
        match kind {
            FrameKind::Key => !self.full(),
            FrameKind::Anchor => self.can_repair() && !self.behind(now),
            FrameKind::Delta => self.holds == Holds::Stream && !self.behind(now),
        }
    }

    pub(super) fn sent(
        &mut self,
        id: u32,
        kind: FrameKind,
        bytes: usize,
        bitrate: u32,
        now: Instant,
    ) {
        if self.holds != Holds::Stream {
            self.holds = Holds::Stream;
            self.in_step_since = Some(now);
        }
        self.anchor_after = None;
        self.said_at = now;
        let start = self.sent.back().map_or(now, |last| last.due.max(now));
        self.sent.push_back(Sent {
            id,
            kind,
            bytes,
            left: (!self.local && self.named.is_none()).then_some(now),
            due: start + crossing(bytes, bitrate.into()),
        });
    }

    /// The viewer goes on without this picture.
    pub(super) fn skip(&mut self, kind: FrameKind, now: Instant) {
        if self.holds == Holds::Stream {
            self.fall(now);
            if self.holds == Holds::Gap {
                self.anchor_after = self.key_after.map(|after| after.min(now + KEY_EVERY));
            }
        }
        if kind == FrameKind::Key {
            self.holds = Holds::Nothing;
        }
    }

    /// Who falls again and again waits longer each time.
    fn fall(&mut self, now: Instant) {
        self.holds = if self.viewing.anchors {
            Holds::Gap
        } else {
            Holds::Nothing
        };
        let quick = self
            .in_step_since
            .take()
            .is_some_and(|since| now.duration_since(since) < STEADY);
        if quick {
            self.key_after = Some(now + KEY_EVERY * (2_u32.pow(self.falls) - 1));
            self.falls = (self.falls + 1).min(MOST_FALLS);
        } else {
            self.key_after = None;
            self.falls = 0;
        }
    }

    /// The viewer took this picture. The answer names the pictures that it cannot show.
    pub(super) fn took(&mut self, frame: u32, now: Instant) -> Option<Broken> {
        let mut missed = Vec::new();
        while let Some(sent) = self
            .sent
            .pop_front_if(|sent| sent.id != frame && precedes(sent.id, frame))
        {
            missed.push(sent);
        }
        let taken = self.sent.pop_front_if(|sent| sent.id == frame);
        if let Some(sent) = &taken
            && let Some(left) = sent.left
        {
            self.speed.took(sent.bytes, left, now);
        }
        self.miss(&missed, taken.as_ref(), 0, now)
    }

    /// The network lost this picture.
    pub(super) fn lost(&mut self, frame: u32, now: Instant) -> Option<Broken> {
        let at = self.sent.iter().position(|sent| sent.id == frame)?;
        let missed = self.sent.remove(at)?;
        self.miss(&[missed], None, at, now)
    }

    fn miss(
        &mut self,
        missed: &[Sent],
        taken: Option<&Sent>,
        later: usize,
        now: Instant,
    ) -> Option<Broken> {
        let from = missed.first()?.id;
        let key = missed.iter().any(|sent| sent.kind == FrameKind::Key);
        let until = taken
            .into_iter()
            .chain(self.sent.iter().skip(later))
            .find(|sent| match sent.kind {
                FrameKind::Key => true,
                FrameKind::Anchor => !key,
                FrameKind::Delta => false,
            })
            .map(|sent| sent.id);
        if until.is_none() {
            if self.holds == Holds::Stream {
                self.fall(now);
            }
            if key {
                self.holds = Holds::LostKey;
            }
            let anchor = missed.iter().rfind(|sent| sent.kind == FrameKind::Anchor);
            if self.holds == Holds::Gap
                && let Some(anchor) = anchor
            {
                self.anchor_after = Some(anchor.due + RETRY_ANCHOR);
            }
        }
        Some(Broken { from, until })
    }

    /// Says that nothing changed, if the viewer waits for a picture.
    pub(super) fn say_unchanged(&mut self, every: Duration, now: Instant) {
        if self.holds == Holds::Stream
            && self.drained()
            && now.duration_since(self.said_at) >= every
            && self.pictures.queued() == 0
        {
            self.said_at = now;
            self.pictures.push(crate::viewer::unchanged());
        }
    }
}

/// The pictures that a viewer cannot show after one was missing, up to the next that needs none before it.
pub(super) struct Broken {
    from: u32,
    until: Option<u32>,
}

impl Broken {
    pub(super) fn has(&self, id: u32) -> bool {
        precedes(self.from, id) && self.until.is_none_or(|until| !precedes(until, id))
    }
}
