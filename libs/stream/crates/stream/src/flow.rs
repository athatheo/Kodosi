use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant},
};

use bytes::Bytes;

use crate::{Codec, Encoded, FrameKind, viewer::Frame};

const WAITING_MOST: usize = 2 * 1024 * 1024;
// Normally drained every 100 ms. A blocked encoder only needs recent references.
const MOST_READY_MARKS: usize = 64;
const WAITING_DRAINED: usize = 256 * 1024;
const LATE: Duration = Duration::from_millis(250);
const FIRST_ACK_WAIT: Duration = Duration::from_millis(400);
const LATE_FOR: Duration = Duration::from_millis(500);
pub(crate) const QUEUED_MOST: usize = 3;
const KEYFRAME_FLOOR: Duration = Duration::from_secs(1);
const LOST_KEY_RETRY: Duration = Duration::from_millis(250);
const FRESH_FOR: Duration = Duration::from_millis(50);
const ANCHOR_FLOOR: Duration = Duration::from_millis(250);
const RETRY_ANCHOR: Duration = Duration::from_millis(500);
const STEADY: Duration = Duration::from_secs(10);
const MOST_FALLS: u32 = 3;
pub const HOPELESS: Duration = Duration::from_secs(15);
const UNCHANGED_EVERY: Duration = Duration::from_millis(250);
const STOOD_STILL: Duration = Duration::from_millis(500);
const QUEUE_LIMIT: Duration = Duration::from_millis(40);
const STEER_EVERY: Duration = Duration::from_millis(250);
const RISE_AFTER: Duration = Duration::from_secs(2);
const ROUND_WINDOW: Duration = Duration::from_secs(10);
const CARRIED_FOR: Duration = Duration::from_secs(1);
const FIRST_BITRATE: u32 = 8_000_000;
const LOWEST_BITRATE: u32 = 250_000;
const HIGHEST_BITRATE: u32 = 40_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    Joining,
    Nothing,
    LostKey,
    Stream,
    Gap,
}

impl Holds {
    const fn after_a_miss(anchors: bool) -> Self {
        if anchors { Self::Gap } else { Self::Nothing }
    }
}

struct Sent {
    id: u32,
    bytes: usize,
    at: Instant,
    kind: FrameKind,
    due: Instant,
    taken: u64,
    heard_at: Instant,
}

struct Seat {
    holds: Holds,
    anchors: bool,
    local: bool,
    going_since: Option<Instant>,
    falls: u32,
    key_after: Option<Instant>,
    anchor_after: Option<Instant>,
    sent: VecDeque<Sent>,
    waiting: usize,
    taken: u64,
    carried: VecDeque<(Instant, u64)>,
    late_since: Option<Instant>,
    heard_at: Instant,
    queue: Option<Duration>,
    pipe_full: bool,
    least_round: Option<Duration>,
    window_least: Option<Duration>,
    window_at: Instant,
    transported: Option<u32>,
    said_at: Instant,
}

impl Seat {
    fn new(anchors: bool, local: bool, now: Instant) -> Self {
        Self {
            holds: Holds::Joining,
            anchors,
            local,
            going_since: None,
            falls: 0,
            key_after: None,
            anchor_after: None,
            sent: VecDeque::new(),
            waiting: 0,
            taken: 0,
            carried: VecDeque::new(),
            late_since: None,
            heard_at: now,
            queue: None,
            pipe_full: false,
            least_round: None,
            window_least: None,
            window_at: now,
            transported: None,
            said_at: now,
        }
    }

    fn lateness(&self, sent: &Sent, now: Instant) -> Duration {
        now.saturating_duration_since(sent.due)
            .saturating_sub(self.least_round.unwrap_or_default())
    }

    fn late(&self, now: Instant) -> bool {
        self.sent
            .front()
            .is_some_and(|oldest| self.lateness(oldest, now) > LATE)
    }

    fn full(&self, queued: usize) -> bool {
        self.waiting > WAITING_MOST || queued >= QUEUED_MOST
    }

    fn behind(&mut self, queued: usize, now: Instant) -> bool {
        let full = self.full(queued);
        if !self.late(now) {
            self.late_since = None;
            return full;
        }
        if full {
            return true;
        }
        // Without a first acknowledgement there is no measured round trip.
        // Allow a distant viewer time to acknowledge the first picture,
        // then stop filling the link at the initial rate.
        if !self.local
            && self.transported.is_none()
            && self.taken == 0
            && self.waiting > WAITING_DRAINED
            && self
                .sent
                .front()
                .is_some_and(|first| now.duration_since(first.at) >= FIRST_ACK_WAIT)
        {
            return true;
        }
        now.duration_since(*self.late_since.get_or_insert(now)) >= LATE_FOR
    }

    fn caught_up(&self, queued: usize, now: Instant) -> bool {
        self.waiting <= WAITING_DRAINED && queued < QUEUED_MOST && !self.late(now)
    }

    // A cached key can reach a late joiner after its mark has been
    // committed. An anchor would supersede that decoder's only reference.
    fn can_recover(&self) -> bool {
        matches!(self.holds, Holds::Stream | Holds::Gap)
            && !self.sent.iter().any(|sent| sent.kind == FrameKind::Key)
    }

    fn fall(&mut self, now: Instant) {
        self.holds = Holds::after_a_miss(self.anchors);
        let quick = self
            .going_since
            .is_some_and(|since| now.duration_since(since) < STEADY);
        if quick {
            self.key_after = Some(now + KEYFRAME_FLOOR * (2_u32.pow(self.falls) - 1));
            self.falls = (self.falls + 1).min(MOST_FALLS);
        } else {
            self.key_after = None;
            self.falls = 0;
        }
        self.going_since = None;
    }

    fn wants_key(&self, anchors: bool, costs_others: bool, queued: usize, now: Instant) -> bool {
        let waits = match self.holds {
            Holds::Joining | Holds::Nothing | Holds::LostKey => true,
            Holds::Gap => !anchors,
            Holds::Stream => false,
        };
        let backs_off = costs_others && self.key_after.is_some_and(|after| now < after);
        waits && !backs_off && self.caught_up(queued, now)
    }

    fn send(&mut self, id: u32, kind: FrameKind, bytes: usize, bitrate: u32, now: Instant) {
        if self.holds != Holds::Stream {
            self.going_since = Some(now);
        }
        self.holds = Holds::Stream;
        self.anchor_after = None;
        // Only outstanding frames can delay this one. A keyframe may have
        // finished much sooner than its estimated time on the wire.
        let start = if let Some(last) = self.sent.back() {
            last.due.max(now)
        } else {
            self.heard_at = now;
            now
        };
        self.said_at = now;
        self.waiting += bytes;
        self.sent.push_back(Sent {
            id,
            bytes,
            at: now,
            kind,
            due: start + crossing(bytes, bitrate),
            taken: self.taken,
            heard_at: self.heard_at,
        });
    }

    fn take(&mut self, frame: u32, now: Instant) -> (Option<Sent>, Vec<Sent>) {
        let mut missed = Vec::new();
        while let Some(sent) = self
            .sent
            .pop_front_if(|sent| sent.id != frame && precedes(sent.id, frame))
        {
            self.waiting -= sent.bytes;
            missed.push(sent);
        }
        let acked = self.sent.pop_front_if(|sent| sent.id == frame);
        if let Some(acked) = &acked {
            self.waiting -= acked.bytes;
            self.taken += u64::try_from(acked.bytes).unwrap_or(u64::MAX);
        }
        if acked.is_some() || !missed.is_empty() {
            self.heard_at = now;
        }
        (acked, missed)
    }

    fn missed(&mut self, key: bool, in_step: bool, now: Instant) {
        if in_step {
            return;
        }
        if self.holds == Holds::Stream {
            self.fall(now);
        }
        if key {
            self.holds = Holds::LostKey;
        }
    }

    fn measure(&mut self, sent: &Sent, steers: bool, now: Instant) {
        if sent.kind == FrameKind::Delta {
            let round = now.duration_since(sent.at);
            self.window_least = Some(self.window_least.map_or(round, |least| least.min(round)));
            self.least_round = Some(self.least_round.map_or(round, |least| least.min(round)));
            if now.duration_since(self.window_at) >= ROUND_WINDOW {
                self.least_round = self.window_least.take();
                self.window_at = now;
            }
        }
        let lateness = self.lateness(sent, now);
        if steers {
            self.queue = Some(lateness);
        }
        // A small update on an otherwise idle link can tell us about
        // delay, but its delivery rate says little about capacity.
        if lateness > QUEUE_LIMIT
            && (!self.sent.is_empty() || sent.due.duration_since(sent.at) >= QUEUE_LIMIT)
        {
            let micros = now.duration_since(sent.heard_at).as_micros();
            let bits = u128::from(self.taken - sent.taken) * 8;
            if let Some(rate) = (bits * 1_000_000).checked_div(micros) {
                self.carried
                    .push_back((now, u64::try_from(rate).unwrap_or(u64::MAX)));
            }
        }
        self.forget_carried(now);
    }

    fn forget_carried(&mut self, now: Instant) {
        while self
            .carried
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > CARRIED_FOR)
        {
            self.carried.pop_front();
        }
    }

    fn carried(&mut self, pipe_full: bool, now: Instant) -> Option<u64> {
        self.forget_carried(now);
        // Only apply the measured ceiling while there is still a backlog.
        // A short stall can clear entirely between steering passes.
        if self.holds == Holds::Stream
            && !pipe_full
            && self
                .sent
                .front()
                .is_none_or(|first| self.lateness(first, now) < QUEUE_LIMIT)
        {
            return None;
        }
        self.carried.iter().map(|(_, rate)| *rate).max()
    }
}

impl Sent {
    fn puts_in_step(&self, key_missed: bool) -> bool {
        match self.kind {
            FrameKind::Key => true,
            FrameKind::Anchor => !key_missed,
            FrameKind::Delta => false,
        }
    }
}

pub(crate) fn precedes(earlier: u32, later: u32) -> bool {
    later.wrapping_sub(earlier) < u32::MAX / 2
}

fn crossing(bytes: usize, bitrate: u32) -> Duration {
    let bits = u64::try_from(bytes).unwrap_or(u64::MAX).saturating_mul(8);
    Duration::from_micros(bits.saturating_mul(1_000_000) / u64::from(bitrate.max(1)))
}

struct MarkedFrame {
    id: u32,
    mark: u64,
    waiting: HashSet<String>,
    taken: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Keyframe,
    Recover,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Delivery {
    pub to: Vec<String>,
    pub ask: Option<Ask>,
}

enum Keyframe {
    Requested,
    Sent,
    Current {
        id: u32,
        codec: Codec,
        bytes: usize,
        message: Bytes,
    },
}

pub struct Flow {
    seats: HashMap<String, Seat>,
    marks: VecDeque<MarkedFrame>,
    held: Vec<u64>,
    anchors: bool,
    bitrate: u32,
    steered_at: Option<Instant>,
    cut_at: Option<Instant>,
    keyframe: Option<(Instant, Keyframe)>,
    recovered_at: Option<Instant>,
    unchanged_at: Option<Instant>,
    catch_up_at: Option<Instant>,
}

impl Default for Flow {
    fn default() -> Self {
        Self::new()
    }
}

impl Flow {
    pub fn new() -> Self {
        Self {
            seats: HashMap::new(),
            marks: VecDeque::new(),
            held: Vec::new(),
            anchors: false,
            bitrate: FIRST_BITRATE,
            steered_at: None,
            cut_at: None,
            keyframe: None,
            recovered_at: None,
            unchanged_at: None,
            catch_up_at: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.seats.is_empty()
    }

    pub fn seat(&mut self, viewer: &str, anchors: bool, local: bool, now: Instant) {
        self.forget(viewer);
        if self.seats.is_empty() {
            self.bitrate = if local {
                HIGHEST_BITRATE
            } else {
                FIRST_BITRATE
            };
            self.cut_at = None;
            self.steered_at = None;
        }
        self.seats
            .insert(viewer.to_owned(), Seat::new(anchors, local, now));
    }

    pub const fn bitrate(&self) -> u32 {
        self.bitrate
    }

    pub fn detail_rate(&self, viewer: &str, now: Instant) -> u32 {
        let Some(seat) = self.seats.get(viewer) else {
            return 0;
        };
        if seat.holds != Holds::Stream
            || seat.pipe_full
            || seat.queue.is_some_and(|delay| delay > QUEUE_LIMIT)
            || seat
                .sent
                .front()
                .is_some_and(|oldest| seat.lateness(oldest, now) > QUEUE_LIMIT)
        {
            return 0;
        }
        self.bitrate.min(seat.transported.unwrap_or(self.bitrate))
    }

    pub fn leave(&mut self, viewer: &str) {
        self.seats.remove(viewer);
        self.forget(viewer);
        if self.seats.is_empty() {
            self.stopped();
        }
    }

    pub fn stopped(&mut self) {
        for seat in self.seats.values_mut() {
            *seat = Seat {
                transported: seat.transported,
                ..Seat::new(seat.anchors, seat.local, seat.said_at)
            };
        }
        self.keyframe = None;
        self.anchors = false;
        self.held.clear();
        self.marks.clear();
        self.catch_up_at = None;
        self.recovered_at = None;
    }

    pub fn invalidate_picture(&mut self) {
        if let Some((_, state @ Keyframe::Current { .. })) = &mut self.keyframe {
            *state = Keyframe::Sent;
        }
    }

    fn expire(&mut self, now: Instant) {
        if let Some((at, _)) = self.keyframe
            && now.duration_since(at) >= FRESH_FOR
        {
            self.invalidate_picture();
        }
    }

    // A new decoder can start with the exact picture everyone is still
    // watching. Never replay a chain of changes, or keep earlier captures.
    pub fn start(
        &mut self,
        now: Instant,
        send: impl Fn(&str, Codec, Bytes) -> bool,
    ) -> Option<Ask> {
        self.expire(now);
        if let Some((at, Keyframe::Requested)) = self.keyframe
            && now.duration_since(at) < KEYFRAME_FLOOR
        {
            return None;
        }
        for (viewer, seat) in &mut self.seats {
            if seat.holds != Holds::Joining {
                continue;
            }
            if let Some((
                _,
                Keyframe::Current {
                    id,
                    codec,
                    bytes,
                    message,
                },
            )) = &self.keyframe
                && send(viewer, *codec, message.clone())
            {
                seat.send(*id, FrameKind::Key, *bytes, self.bitrate, now);
                if let Some(marked) = self.marks.back_mut().filter(|frame| frame.id == *id) {
                    marked.waiting.insert(viewer.clone());
                }
            } else {
                self.keyframe_asked(now);
                return Some(Ask::Keyframe);
            }
        }
        None
    }

    pub fn broadcast(
        &mut self,
        id: u32,
        picture: Encoded,
        now: Instant,
        queued: impl Fn(&str) -> usize,
        send: impl Fn(&str, Codec, Bytes) -> bool,
    ) -> Option<Ask> {
        if let Some(tile) = picture.detail.as_ref().filter(|update| update.is_tile()) {
            for (viewer, seat) in &self.seats {
                // A slow initial keyframe can still be in transit when a
                // static page finishes painting. Pace these tiles per viewer
                // rather than permanently losing the rest of the page.
                if seat.holds == Holds::Stream {
                    send(viewer, picture.codec, tile.bytes().clone());
                }
            }
            return None;
        }
        let bytes = picture.payload_len();
        let codec = picture.codec;
        let kind = picture.kind;
        let delivery = self.frame(id, kind, picture.mark, bytes, now, queued);
        if !delivery.to.is_empty() {
            let message = Frame {
                id,
                codec,
                kind,
                region: picture.region,
                detail: picture.detail,
                data: picture.data,
            }
            .encode();
            for viewer in &delivery.to {
                if !send(viewer, codec, message.clone()) {
                    self.lost(viewer, id, now);
                }
            }
            if kind == FrameKind::Key && bytes <= WAITING_MOST {
                self.keyframe = Some((
                    now,
                    Keyframe::Current {
                        id,
                        codec,
                        bytes,
                        message,
                    },
                ));
            }
        }
        delivery.ask
    }

    pub fn frame(
        &mut self,
        id: u32,
        kind: FrameKind,
        mark: Option<u64>,
        bytes: usize,
        now: Instant,
        queued: impl Fn(&str) -> usize,
    ) -> Delivery {
        self.invalidate_picture();
        let mut delivery = Delivery::default();
        self.catch_up_at = (kind == FrameKind::Delta).then(|| now + UNCHANGED_EVERY);
        if kind == FrameKind::Key {
            self.marks.clear();
            self.anchors = false;
            self.held.clear();
            self.keyframe = Some((now, Keyframe::Sent));
        }
        for (viewer, seat) in &mut self.seats {
            let waiting = queued(viewer);
            let behind = seat.behind(waiting, now);
            let takes = match kind {
                // A full pipe must not keep the reference for everyone
                // else waiting on a picture it cannot deliver yet.
                FrameKind::Key => !seat.full(waiting),
                FrameKind::Anchor => seat.can_recover() && !behind,
                FrameKind::Delta => seat.holds == Holds::Stream && !behind,
            };
            if takes {
                seat.send(id, kind, bytes, self.bitrate, now);
                delivery.to.push(viewer.clone());
            } else {
                if seat.holds == Holds::Stream {
                    // Remember a full pipe even if it drains before the next rate decision.
                    seat.pipe_full |= waiting >= QUEUED_MOST;
                    seat.fall(now);
                    // When the pipe fills again right after a repair, another
                    // anchor can cost everyone a keyframe. Back off for at most
                    // one refresh interval while others are still moving.
                    if seat.holds == Holds::Gap {
                        seat.anchor_after =
                            seat.key_after.map(|after| after.min(now + KEYFRAME_FLOOR));
                    }
                }
                if kind == FrameKind::Key {
                    seat.holds = Holds::Nothing;
                }
            }
        }
        if let Some(mark) = mark {
            self.anchors = true;
            let missed = self.seats.values().any(|seat| seat.holds == Holds::Gap);
            if !missed && !delivery.to.is_empty() {
                self.marks.push_back(MarkedFrame {
                    id,
                    mark,
                    waiting: delivery.to.iter().cloned().collect(),
                    taken: false,
                });
            }
        }
        delivery.ask = self.ask(now, queued);
        delivery
    }

    pub fn lost(&mut self, viewer: &str, id: u32, now: Instant) {
        let Some(seat) = self.seats.get_mut(viewer) else {
            return;
        };
        let Some(at) = seat.sent.iter().position(|sent| sent.id == id) else {
            return;
        };
        let Some(missed) = seat.sent.remove(at) else {
            return;
        };
        seat.waiting -= missed.bytes;
        self.miss(viewer, &[missed], None, at, now);
    }

    fn miss(
        &mut self,
        viewer: &str,
        missed: &[Sent],
        acked: Option<&Sent>,
        later: usize,
        now: Instant,
    ) {
        let (Some(oldest), Some(seat)) = (missed.first(), self.seats.get_mut(viewer)) else {
            return;
        };
        let key = missed.iter().any(|sent| sent.kind == FrameKind::Key);
        let in_step = acked
            .into_iter()
            .chain(seat.sent.iter().skip(later))
            .find(|sent| sent.puts_in_step(key))
            .map(|sent| sent.id);
        seat.missed(key, in_step.is_some(), now);
        // A missing delta needs a prompt repair. If the repair itself was
        // lost, give a struggling observer time before refreshing everyone.
        if in_step.is_none()
            && seat.holds == Holds::Gap
            && let Some(repair) = missed
                .iter()
                .rev()
                .find(|sent| sent.kind == FrameKind::Anchor)
        {
            seat.anchor_after = Some(repair.at + RETRY_ANCHOR);
        }
        let from = oldest.id;
        self.marks.retain(|marked| {
            let broken = precedes(from, marked.id)
                && in_step.is_none_or(|until| marked.id != until && precedes(marked.id, until));
            !(broken && marked.waiting.contains(viewer))
        });
        self.settle();
    }

    pub fn reset(
        &mut self,
        viewer: &str,
        now: Instant,
        queued: impl Fn(&str) -> usize,
    ) -> Option<Ask> {
        self.seats.get_mut(viewer)?.holds = Holds::Nothing;
        self.forget(viewer);
        self.ask(now, queued)
    }

    // A local controller can switch from a native layer to encoded video.
    // In either case only remote viewers have a network to pace.
    fn remote_controller<'a>(&self, control: Option<&'a str>) -> Option<&'a str> {
        control.filter(|viewer| self.seats.get(*viewer).is_some_and(|seat| !seat.local))
    }

    // Waiting for the next steering pass after a bandwidth drop can queue
    // seconds of video. Apply a cut as soon as one link determines the rate.
    // Increases and shared estimates stay on the normal schedule.
    pub fn rate(
        &mut self,
        viewer: &str,
        bitrate: u64,
        control: Option<&str>,
        now: Instant,
    ) -> Option<u32> {
        let seat = self.seats.get_mut(viewer)?;
        seat.transported = (bitrate > 0).then(|| Self::encoder_bitrate(bitrate));
        let rate = seat.transported?;
        if seat.local || rate >= self.bitrate {
            return None;
        }
        let follows = match self.remote_controller(control) {
            Some(controller) => controller == viewer,
            None => self
                .seats
                .iter()
                .all(|(id, seat)| id == viewer || seat.local),
        };
        if !follows {
            return None;
        }
        self.set_bitrate(rate, now)
    }

    pub fn keyframe_asked(&mut self, now: Instant) {
        self.keyframe = Some((now, Keyframe::Requested));
        self.catch_up_at = None;
    }

    fn keyframe_due(&self, now: Instant, queued: &impl Fn(&str) -> usize) -> bool {
        let Some((at, state)) = &self.keyframe else {
            return true;
        };
        let elapsed = now.duration_since(*at);
        if elapsed >= KEYFRAME_FLOOR {
            return true;
        }
        if elapsed < LOST_KEY_RETRY || matches!(state, Keyframe::Requested) {
            return false;
        }
        // Replace one lost datagram refresh early only when every other
        // decoder got its reference and has room for another full picture.
        let mut lost = false;
        for (viewer, seat) in &self.seats {
            match seat.holds {
                Holds::LostKey
                    if !lost
                        && !seat.local
                        && seat.transported.is_some()
                        && seat.falls < MOST_FALLS =>
                {
                    lost = true
                }
                Holds::Stream if seat.can_recover() && seat.caught_up(queued(viewer), now) => {}
                _ => return false,
            }
        }
        lost
    }

    pub fn ask(&mut self, now: Instant, queued: impl Fn(&str) -> usize) -> Option<Ask> {
        let anchors = self.anchors;
        // After motion stops, let a lagging observer see the final picture
        // once without spending the rest of its backoff on a stale screen.
        let settled = self.catch_up_at.is_some_and(|at| now >= at);
        let costs_others = !settled && self.seats.values().any(|seat| seat.holds == Holds::Stream);
        let wants_key = self.keyframe_due(now, &queued)
            && self
                .seats
                .iter()
                .any(|(viewer, seat)| seat.wants_key(anchors, costs_others, queued(viewer), now));
        if wants_key {
            self.keyframe_asked(now);
            return Some(Ask::Keyframe);
        }
        // A new viewer can wait for a full keyframe while an existing
        // decoder catches up from a reference it already holds.
        let wants_anchor = anchors
            && self.seats.iter().any(|(viewer, seat)| {
                seat.holds == Holds::Gap
                    && seat.can_recover()
                    && (!costs_others || seat.anchor_after.is_none_or(|after| now >= after))
                    && seat.caught_up(queued(viewer), now)
            });
        let allowed = wants_anchor
            && self
                .recovered_at
                .is_none_or(|at| now.duration_since(at) >= ANCHOR_FLOOR);
        if allowed {
            self.recovered_at = Some(now);
        }
        allowed.then_some(Ask::Recover)
    }

    pub fn ack(&mut self, viewer: &str, frame: u32, now: Instant) {
        let Some(seat) = self.seats.get_mut(viewer) else {
            return;
        };
        let (acked, missed) = seat.take(frame, now);
        if let Some(sent) = &acked {
            let steers = self.cut_at.is_none_or(|cut| sent.at > cut);
            seat.measure(sent, steers, now);
        }
        self.miss(viewer, &missed, acked.as_ref(), 0, now);
        for marked in &mut self.marks {
            if precedes(marked.id, frame) && marked.waiting.remove(viewer) {
                marked.taken = true;
            }
        }
        self.settle();
    }

    // No command left the host. Recheck the current viewers and picture on
    // the next pass instead of resending a repair for a retired capture.
    pub fn unsent(&mut self, ask: Ask) {
        match ask {
            Ask::Keyframe => self.keyframe = None,
            Ask::Recover => self.recovered_at = None,
        }
    }

    pub fn has_held(&self) -> bool {
        !self.held.is_empty()
    }

    pub fn held(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.held)
    }

    pub fn hopeless(&mut self, now: Instant) -> Vec<String> {
        let gone: Vec<String> = self
            .seats
            .iter()
            .filter(|(_, seat)| {
                !seat.sent.is_empty() && now.duration_since(seat.heard_at) >= HOPELESS
            })
            .map(|(viewer, _)| viewer.clone())
            .collect();
        for viewer in &gone {
            self.leave(viewer);
        }
        gone
    }

    pub fn unchanged(&mut self, now: Instant, queued: impl Fn(&str) -> usize) -> Vec<String> {
        let stood_still = self
            .unchanged_at
            .replace(now)
            .is_some_and(|at| now.saturating_duration_since(at) >= STOOD_STILL);
        if stood_still {
            return Vec::new();
        }
        self.seats
            .iter_mut()
            .filter(|(viewer, seat)| {
                seat.holds == Holds::Stream
                    && seat.sent.is_empty()
                    && now.duration_since(seat.said_at) >= UNCHANGED_EVERY
                    && queued(viewer) == 0
            })
            .map(|(viewer, seat)| {
                seat.said_at = now;
                viewer.clone()
            })
            .collect()
    }

    fn forget(&mut self, viewer: &str) {
        for marked in &mut self.marks {
            marked.waiting.remove(viewer);
        }
        self.settle();
    }

    fn settle(&mut self) {
        let held = &mut self.held;
        self.marks.retain(|marked| {
            if !marked.waiting.is_empty() {
                return true;
            }
            if marked.taken {
                held.push(marked.mark);
            }
            false
        });
        if held.len() > MOST_READY_MARKS {
            held.drain(..held.len() - MOST_READY_MARKS);
        }
    }

    pub fn steer(&mut self, control: Option<&str>, now: Instant) -> Option<u32> {
        self.expire(now);
        if self.is_empty() {
            return None;
        }
        // The person sending input should not wait out an observer's
        // backoff. The shared keyframe limit still applies.
        if let Some(seat) = control.and_then(|viewer| self.seats.get_mut(viewer)) {
            seat.key_after = None;
            seat.anchor_after = None;
        }
        if self
            .steered_at
            .is_some_and(|at| now.duration_since(at) < STEER_EVERY)
        {
            return None;
        }
        self.steered_at = Some(now);
        let followed = self.remote_controller(control);
        let mut queue = None;
        let mut carried: Option<u64> = None;
        let mut transported: Option<u32> = None;
        let mut linked = false;
        let mut full = false;
        for (viewer, seat) in &mut self.seats {
            let fresh = seat.queue.take();
            let pipe_full = std::mem::take(&mut seat.pipe_full);
            if seat.local || followed.is_some_and(|followed| viewer.as_str() != followed) {
                continue;
            }
            if let Some(rate) = seat.transported {
                transported = Some(transported.map_or(rate, |least| least.min(rate)));
                continue;
            }
            linked = true;
            full |= pipe_full;
            if seat.holds == Holds::Stream {
                queue = queue.max(fresh);
            }
            if let Some(rate) = seat.carried(pipe_full, now) {
                carried = Some(carried.map_or(rate, |least| least.min(rate)));
            }
        }
        let mut bitrate = if !linked {
            transported.unwrap_or(HIGHEST_BITRATE)
        } else if full || queue.is_some_and(|queue| queue > QUEUE_LIMIT) {
            self.bitrate / 5 * 4
        } else if queue.is_some_and(|queue| queue < QUEUE_LIMIT / 2)
            && self
                .cut_at
                .is_none_or(|at| now.duration_since(at) >= RISE_AFTER)
        {
            self.bitrate.saturating_add(self.bitrate / 16)
        } else {
            self.bitrate
        };
        if let Some(carried) = carried {
            bitrate = bitrate.min(u32::try_from(carried / 20 * 17).unwrap_or(u32::MAX));
        }
        if let Some(transported) = transported {
            bitrate = bitrate.min(transported);
        }
        self.set_bitrate(bitrate, now)
    }

    /// Map a link estimate to the range used by the video encoder.
    pub fn encoder_bitrate(bitrate: u64) -> u32 {
        u32::try_from(bitrate)
            .unwrap_or(u32::MAX)
            .clamp(LOWEST_BITRATE, HIGHEST_BITRATE)
    }

    fn set_bitrate(&mut self, bitrate: u32, now: Instant) -> Option<u32> {
        let bitrate = Self::encoder_bitrate(u64::from(bitrate));
        if bitrate < self.bitrate {
            self.cut_at = Some(now);
        }
        (bitrate != self.bitrate).then(|| {
            self.bitrate = bitrate;
            bitrate
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow_with(viewers: &[&str], now: Instant) -> Flow {
        let mut flow = Flow::new();
        for viewer in viewers {
            flow.seat(viewer, true, false, now);
        }
        flow
    }

    fn none(_: &str) -> usize {
        0
    }

    fn after(now: Instant, millis: u64) -> Instant {
        now + Duration::from_millis(millis)
    }

    fn send(flow: &mut Flow, id: u32, kind: FrameKind, now: Instant) -> Delivery {
        let mut delivery = flow.frame(id, kind, None, 100, now, none);
        delivery.to.sort();
        delivery
    }

    struct Link {
        viewer: &'static str,
        rate: u64,
        round: Duration,
    }

    fn stream(
        flow: &mut Flow,
        links: &[Link],
        ids: std::ops::RangeInclusive<u32>,
        bytes: usize,
        every: Duration,
        start: Instant,
    ) -> Vec<(Instant, &'static str, u32)> {
        let mut free_at = vec![start; links.len()];
        let mut acks = Vec::new();
        for (frame, id) in ids.enumerate() {
            let at = start + every * u32::try_from(frame).unwrap();
            ack_until(flow, &mut acks, Some(at));
            let delivery = flow.frame(id, FrameKind::Delta, None, bytes, at, none);
            for (link, free_at) in links.iter().zip(&mut free_at) {
                if delivery.to.iter().any(|viewer| viewer == link.viewer) {
                    let bits = u64::try_from(bytes).unwrap() * 8;
                    *free_at =
                        (*free_at).max(at) + Duration::from_micros(bits * 1_000_000 / link.rate);
                    acks.push((*free_at + link.round, link.viewer, id));
                }
            }
        }
        acks
    }

    fn ack_until(
        flow: &mut Flow,
        acks: &mut Vec<(Instant, &'static str, u32)>,
        until: Option<Instant>,
    ) -> Option<Instant> {
        acks.sort_by_key(|(at, ..)| *at);
        let due = acks
            .iter()
            .take_while(|(at, ..)| until.is_none_or(|until| *at <= until))
            .count();
        let mut last = None;
        for (at, viewer, id) in acks.drain(..due) {
            flow.ack(viewer, id, at);
            last = Some(at);
        }
        last
    }

    fn slow_and_fast(mark: Option<u64>, anchors: bool) -> (Flow, Instant) {
        let now = Instant::now();
        let mut flow = Flow::new();
        flow.seat("slow", anchors, false, now);
        flow.seat("fast", true, false, now);
        flow.frame(1, FrameKind::Key, mark, 100, now, none);
        flow.frame(2, FrameKind::Delta, None, 100, after(now, 10), none);
        for viewer in ["slow", "fast"] {
            flow.ack(viewer, 1, after(now, 10));
            flow.ack(viewer, 2, after(now, 10));
        }
        for (id, at) in [(3, 100), (4, 400), (5, 899)] {
            assert_eq!(
                send(&mut flow, id, FrameKind::Delta, after(now, at)).to,
                ["fast", "slow"]
            );
            flow.ack("fast", id, after(now, at));
        }
        let late = send(&mut flow, 6, FrameKind::Delta, after(now, 900));
        assert_eq!(late.to, ["fast"]);
        assert_eq!(late.ask, None);
        flow.ack("fast", 6, after(now, 900));
        for id in 3..=5 {
            flow.ack("slow", id, after(now, 950));
        }
        (flow, now)
    }

    #[test]
    fn a_join_waiting_for_a_key_does_not_delay_recovery_of_the_controller() {
        let now = Instant::now();
        let mut flow = flow_with(&["controller"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.ack("controller", 1, now);
        flow.frame(2, FrameKind::Delta, Some(20), 100, now, none);
        flow.ack("controller", 2, now);
        assert_eq!(flow.held(), [20]);
        send(&mut flow, 3, FrameKind::Delta, now);
        flow.lost("controller", 3, now);
        flow.seat("observer", true, false, now);

        assert_eq!(flow.ask(after(now, 40), none), Some(Ask::Recover));
        assert_eq!(flow.ask(after(now, 50), none), None);
        assert_eq!(
            send(&mut flow, 4, FrameKind::Anchor, after(now, 60)).to,
            ["controller"]
        );
        assert_eq!(flow.ask(now + KEYFRAME_FLOOR, none), Some(Ask::Keyframe));
        assert_eq!(
            send(&mut flow, 5, FrameKind::Key, now + KEYFRAME_FLOOR).to,
            ["controller", "observer"]
        );
    }

    fn repeated_misses(start: Instant) -> Flow {
        let mut flow = Flow::new();
        flow.seat("controller", false, false, start);
        flow.seat("observer", false, false, start);
        for attempt in 0..4 {
            let key = 2 * attempt + 1;
            let at = start + KEYFRAME_FLOOR * attempt;
            send(&mut flow, key, FrameKind::Key, at);
            flow.ack("controller", key, at);
            flow.ack("observer", key, at);
            let next = after(at, 16);
            send(&mut flow, key + 1, FrameKind::Delta, next);
            flow.ack("controller", key + 1, next);
            flow.lost("observer", key + 1, next);
        }
        flow
    }

    #[test]
    fn taking_control_stops_the_long_observer_backoff_but_keeps_the_shared_retry_limit() {
        let start = Instant::now();
        let mut flow = repeated_misses(start);
        let handoff = after(start, 3800);
        send(&mut flow, 9, FrameKind::Delta, handoff);
        flow.ack("controller", 9, handoff);
        flow.steer(Some("observer"), handoff);
        assert_eq!(flow.ask(handoff, none), None);
        assert_eq!(flow.ask(after(start, 4000), none), Some(Ask::Keyframe));
        assert_eq!(flow.ask(after(start, 4010), none), None);
    }

    #[test]
    fn a_lone_viewer_can_replace_a_lost_refresh_without_waiting_a_second() {
        let now = Instant::now();
        let mut flow = flow_with(&["viewer"], now);
        flow.rate("viewer", 8_000_000, None, now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.ack("viewer", 1, after(now, 35));
        let loss = after(now, 2_000);
        send(&mut flow, 2, FrameKind::Delta, loss);
        flow.lost("viewer", 2, loss);
        assert_eq!(flow.ask(loss, none), Some(Ask::Keyframe));
        let refresh = after(loss, 30);
        send(&mut flow, 3, FrameKind::Key, refresh);
        let retry = refresh + LOST_KEY_RETRY;
        let before = retry - Duration::from_millis(1);
        flow.lost("viewer", 3, before);
        assert_eq!(flow.ask(before, none), None);
        assert_eq!(flow.ask(retry, |_| QUEUED_MOST), None);
        assert_eq!(flow.ask(retry, none), Some(Ask::Keyframe));
        assert_eq!(flow.ask(after(retry, 350), none), None);

        // Losing that retry as well must not start a keyframe loop.
        let sent = after(retry, 370);
        send(&mut flow, 4, FrameKind::Key, sent);
        flow.lost("viewer", 4, after(sent, 270));
        assert_eq!(flow.ask(after(sent, 500), none), None);
        assert_eq!(flow.ask(sent + KEYFRAME_FLOOR, none), Some(Ask::Keyframe));
    }

    #[test]
    fn an_early_shared_retry_waits_for_the_other_decoder_to_drain() {
        let now = Instant::now();
        let retry = now + LOST_KEY_RETRY;
        let mut flow = flow_with(&["phone", "watching"], now);
        flow.rate("phone", 8_000_000, None, now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.lost("phone", 1, retry);
        assert_eq!(flow.ask(retry, none), None);
        flow.ack("watching", 1, retry);
        assert_eq!(
            flow.ask(retry, |viewer| if viewer == "watching" {
                QUEUED_MOST
            } else {
                0
            }),
            None
        );
        assert_eq!(flow.ask(retry, none), Some(Ask::Keyframe));
    }

    #[test]
    fn early_key_retries_require_one_lost_key_on_a_datagram_path() {
        let now = Instant::now();
        let later = after(now, 300);
        for (direct, shared, key) in [
            (false, false, true),
            (true, true, true),
            (true, false, false),
        ] {
            let mut flow = Flow::new();
            flow.seat("viewer", false, false, now);
            if direct {
                flow.rate("viewer", 8_000_000, None, now);
            }
            if shared {
                flow.seat("watching", false, false, now);
            }
            send(&mut flow, 1, FrameKind::Key, now);
            if shared {
                flow.rate("watching", 8_000_000, None, now);
                flow.lost("watching", 1, later);
            }
            if key {
                flow.lost("viewer", 1, later);
            } else {
                flow.ack("viewer", 1, later);
                send(&mut flow, 2, FrameKind::Delta, later);
                flow.lost("viewer", 2, later);
            }
            assert_eq!(flow.ask(later, none), None);
            assert_eq!(flow.ask(now + KEYFRAME_FLOOR, none), Some(Ask::Keyframe));
        }
    }

    #[test]
    fn an_old_loss_cannot_trigger_an_early_retry_of_a_new_refresh() {
        let now = Instant::now();
        let mut flow = flow_with(&["viewer"], now);
        flow.rate("viewer", 8_000_000, None, now);
        send(&mut flow, 1, FrameKind::Key, now);
        let next = after(now, 2_000);
        send(&mut flow, 2, FrameKind::Key, next);
        flow.lost("viewer", 1, after(next, 300));
        assert_eq!(flow.ask(after(next, 310), none), None);
        flow.lost("viewer", 2, after(next, 320));
        flow.rate("viewer", 0, None, after(next, 330));
        assert_eq!(flow.ask(after(next, 340), none), None);
        assert_eq!(flow.ask(next + KEYFRAME_FLOOR, none), Some(Ask::Keyframe));
    }

    #[test]
    fn a_blocked_observer_cannot_hold_up_a_new_decoding_reference() {
        let start = Instant::now();
        let mut flow = flow_with(&["controller", "observer"], start);
        send(&mut flow, 1, FrameKind::Key, start);
        flow.ack("controller", 1, start);
        let full = |viewer: &str| if viewer == "observer" { QUEUED_MOST } else { 0 };
        let now = after(start, 300);
        let key = flow.frame(2, FrameKind::Key, Some(11), 200, now, full);
        assert_eq!(key.to, ["controller"]);
        flow.ack("controller", 2, now);
        assert_eq!(flow.held(), [11]);
        flow.ack("observer", 1, now);
        assert_eq!(
            send(&mut flow, 3, FrameKind::Anchor, now).to,
            ["controller"]
        );
        assert_eq!(flow.ask(now + KEYFRAME_FLOOR, full), None);
        assert_eq!(flow.ask(now + KEYFRAME_FLOOR, none), Some(Ask::Keyframe));
        assert_eq!(
            send(&mut flow, 4, FrameKind::Key, now + KEYFRAME_FLOOR).to,
            ["controller", "observer"]
        );
    }

    fn lost_repair(start: Instant) -> Flow {
        let mut flow = flow_with(&["controller", "observer"], start);
        flow.frame(1, FrameKind::Key, Some(10), 100, start, none);
        for viewer in ["controller", "observer"] {
            flow.ack(viewer, 1, start);
        }
        assert_eq!(flow.held(), [10]);
        let next = after(start, 20);
        send(&mut flow, 2, FrameKind::Delta, next);
        flow.ack("controller", 2, next);
        flow.lost("observer", 2, next);
        assert_eq!(flow.ask(next, none), Some(Ask::Recover));
        let repaired = after(start, 40);
        assert_eq!(
            send(&mut flow, 3, FrameKind::Anchor, repaired).to,
            ["controller", "observer"]
        );
        flow.ack("controller", 3, repaired);
        flow.lost("observer", 3, repaired);
        flow
    }

    #[test]
    fn a_late_loss_report_does_not_restart_the_repair_delay() {
        let now = Instant::now();
        let mut flow = lost_repair(now);
        let next = after(now, 540);
        assert_eq!(
            send(&mut flow, 4, FrameKind::Delta, next).ask,
            Some(Ask::Recover)
        );
        let retry = after(next, 10);
        send(&mut flow, 5, FrameKind::Anchor, retry);
        flow.ack("controller", 5, retry);
        let report = retry + RETRY_ANCHOR;
        send(&mut flow, 6, FrameKind::Delta, report);
        flow.lost("observer", 5, report);
        assert_eq!(flow.ask(report, none), Some(Ask::Recover));
    }

    #[test]
    fn a_lost_repair_backs_off_only_the_observer_during_motion() {
        let now = Instant::now();
        let mut flow = lost_repair(now);
        let next = after(now, 290);
        let motion = send(&mut flow, 4, FrameKind::Delta, next);
        assert_eq!(motion.to, ["controller"]);
        assert_eq!(motion.ask, None);
        flow.ack("controller", 4, next);
        flow.steer(Some("observer"), next);
        assert_eq!(flow.ask(next, none), Some(Ask::Recover));
    }

    #[test]
    fn a_lost_repair_does_not_delay_other_viewers_or_the_final_picture() {
        let now = Instant::now();
        let mut flow = lost_repair(now);
        let next = after(now, 290);
        assert_eq!(send(&mut flow, 4, FrameKind::Delta, next).ask, None);
        flow.lost("controller", 4, next);
        assert_eq!(flow.ask(next, none), Some(Ask::Recover));
        assert_eq!(
            send(&mut flow, 5, FrameKind::Anchor, next).to,
            ["controller", "observer"]
        );
        for viewer in ["controller", "observer"] {
            flow.ack(viewer, 5, next);
        }
        send(&mut flow, 6, FrameKind::Delta, after(next, 260));
        flow.lost("observer", 6, after(next, 260));
        assert_eq!(flow.ask(after(next, 260), none), Some(Ask::Recover));

        let mut flow = lost_repair(now);
        let motion = after(now, 100);
        send(&mut flow, 4, FrameKind::Delta, motion);
        flow.ack("controller", 4, motion);
        assert_eq!(flow.ask(motion + UNCHANGED_EVERY, none), Some(Ask::Recover));
    }

    fn overloaded_observer() -> (Flow, Instant) {
        let start = Instant::now();
        let mut flow = flow_with(&["controller", "observer"], start);
        flow.frame(1, FrameKind::Key, Some(10), 100, start, none);
        for viewer in ["controller", "observer"] {
            flow.ack(viewer, 1, start);
        }
        let full = |viewer: &str| if viewer == "observer" { QUEUED_MOST } else { 0 };
        let first = after(start, 20);
        flow.frame(2, FrameKind::Delta, None, 100, first, full);
        assert_eq!(flow.ask(first, none), Some(Ask::Recover));
        let repair = after(start, 40);
        send(&mut flow, 3, FrameKind::Anchor, repair);
        flow.ack("observer", 3, repair);
        flow.ack("controller", 3, repair);

        // Its pipe filled again immediately after accepting the repair.
        flow.frame(4, FrameKind::Delta, None, 100, after(start, 60), full);
        (flow, first + ANCHOR_FLOOR)
    }

    #[test]
    fn an_overloaded_observer_cannot_force_continuous_anchor_repairs() {
        let (mut flow, moving) = overloaded_observer();
        let next = send(&mut flow, 5, FrameKind::Delta, moving);
        assert_eq!(next.to, ["controller"]);
        assert_eq!(next.ask, None);
        assert_eq!(flow.ask(moving + UNCHANGED_EVERY, none), Some(Ask::Recover));
    }

    #[test]
    fn taking_control_releases_the_observers_anchor_backoff() {
        let (mut flow, moving) = overloaded_observer();
        send(&mut flow, 5, FrameKind::Delta, moving);
        flow.steer(Some("observer"), moving);
        assert_eq!(flow.ask(moving, none), Some(Ask::Recover));
    }

    #[test]
    fn an_observer_can_catch_up_once_when_motion_stops() {
        let now = Instant::now();
        let mut flow = repeated_misses(now);
        assert_eq!(flow.ask(after(now, 3900), none), None);
        let last = after(now, 4000);
        let moved = send(&mut flow, 9, FrameKind::Delta, last);
        assert_eq!(moved.to, ["controller"]);
        assert_eq!(moved.ask, None);
        flow.ack("controller", 9, last);
        assert_eq!(flow.ask(after(last, 100), none), None);
        let quiet = last + UNCHANGED_EVERY;
        assert_eq!(flow.ask(quiet, |_| QUEUED_MOST), None);
        assert_eq!(flow.ask(quiet, none), Some(Ask::Keyframe));
        assert_eq!(flow.ask(quiet + KEYFRAME_FLOOR, none), None);

        let next = after(quiet, 1100);
        assert_eq!(
            send(&mut flow, 10, FrameKind::Key, next).to,
            ["controller", "observer"]
        );
        flow.ack("controller", 10, next);
        flow.lost("observer", 10, next);
        assert_eq!(flow.ask(next + KEYFRAME_FLOOR, none), None);
    }

    #[test]
    fn a_steady_observer_no_longer_pays_for_old_misses() {
        let now = Instant::now();
        let mut flow = repeated_misses(now);
        let recovered = after(now, 4000);
        send(&mut flow, 9, FrameKind::Key, recovered);
        flow.ack("observer", 9, recovered);
        flow.ack("controller", 9, recovered);
        let next = recovered + STEADY;
        send(&mut flow, 10, FrameKind::Delta, next);
        flow.ack("controller", 10, next);
        flow.lost("observer", 10, next);
        assert_eq!(flow.ask(next, none), Some(Ask::Keyframe));
    }

    #[test]
    fn a_full_reliable_pipe_backs_off_once_even_if_the_last_ack_was_fast() {
        let now = Instant::now();
        let mut flow = flow_with(&["phone"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.ack("phone", 1, after(now, 10));
        send(&mut flow, 2, FrameKind::Delta, after(now, 20));
        let missed = flow.frame(3, FrameKind::Delta, None, 3000, after(now, 30), |_| {
            QUEUED_MOST
        });
        assert!(missed.to.is_empty());
        flow.ack("phone", 2, after(now, 40));
        assert_eq!(
            flow.steer(None, after(now, 100)),
            Some(FIRST_BITRATE / 5 * 4)
        );
        assert_eq!(flow.steer(None, after(now, 400)), None);
    }

    #[test]
    fn a_full_observer_pipe_does_not_cut_a_controllers_rate_after_handoff() {
        let now = Instant::now();
        let mut flow = flow_with(&["controller", "observer"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        let missed = flow.frame(2, FrameKind::Delta, None, 3000, after(now, 30), |viewer| {
            if viewer == "observer" { QUEUED_MOST } else { 0 }
        });
        assert_eq!(missed.to, ["controller"]);
        assert_eq!(flow.steer(Some("controller"), after(now, 100)), None);
        assert_eq!(flow.steer(Some("observer"), after(now, 400)), None);
    }

    #[test]
    fn speculative_frames_are_bounded_until_a_reliable_viewer_answers() {
        let now = Instant::now();
        let mut flow = Flow::new();
        for viewer in ["first", "answered", "transport"] {
            flow.seat(viewer, false, false, now);
        }
        flow.seat("local", false, true, now);
        assert_eq!(flow.rate("transport", 1_000_000, None, now), None);
        flow.frame(1, FrameKind::Key, None, 50_000, now, none);
        flow.ack("answered", 1, after(now, 100));
        flow.frame(2, FrameKind::Delta, None, 300_000, after(now, 150), none);
        assert_eq!(
            send(&mut flow, 3, FrameKind::Delta, after(now, 399))
                .to
                .len(),
            4
        );
        let next = send(&mut flow, 4, FrameKind::Delta, after(now, 400));
        assert_eq!(next.to, ["answered", "local", "transport"]);
        for id in 1..=3 {
            flow.ack("first", id, after(now, 650));
        }
        assert_eq!(flow.ask(now + KEYFRAME_FLOOR, none), Some(Ask::Keyframe));
        assert_eq!(
            send(&mut flow, 5, FrameKind::Key, now + KEYFRAME_FLOOR)
                .to
                .len(),
            4
        );
    }

    #[test]
    fn transport_cuts_do_not_bypass_limits_or_speed_up_recovery() {
        let now = Instant::now();
        let mut flow = Flow::new();
        assert_eq!(flow.steer(None, now), None);
        let control = Some("remote");
        flow.seat("remote", false, false, now);
        assert_eq!(flow.steer(control, now), None);
        let cut = after(now, 5);
        assert_eq!(flow.rate("remote", 1, control, cut), Some(LOWEST_BITRATE));
        assert_eq!(flow.rate("remote", 1, control, cut), None);
        assert_eq!(flow.rate("remote", u64::MAX, control, cut), None);
        assert_eq!(flow.steer(control, cut), None);
        assert_eq!(flow.bitrate(), LOWEST_BITRATE);
        assert_eq!(
            flow.steer(control, now + STEER_EVERY),
            Some(HIGHEST_BITRATE)
        );
        flow.leave("remote");
        flow.seat("mac", true, true, now + STEER_EVERY);
        assert_eq!(flow.rate("mac", 1, Some("mac"), now + STEER_EVERY), None);
        assert_eq!(flow.bitrate(), HIGHEST_BITRATE);
    }

    #[test]
    fn local_video_cannot_hide_the_remote_viewers_bandwidth() {
        let now = Instant::now();
        let mut flow = Flow::new();
        let control = Some("mac");
        flow.seat("mac", false, true, now);
        flow.seat("phone", false, false, now);
        let cut = flow.rate("phone", 3_000_000, control, now);
        let steered = flow.steer(control, now);
        assert_eq!(flow.bitrate(), 3_000_000);
        assert_eq!(cut, Some(3_000_000));
        assert_eq!(steered, None);
        assert_eq!(flow.rate("mac", 200_000, control, now), None);
        assert_eq!(flow.rate("phone", 5_000_000, control, now), None);
        assert_eq!(flow.steer(control, now + STEER_EVERY), Some(5_000_000));
        flow.leave("phone");
        assert_eq!(
            flow.steer(control, now + STEER_EVERY * 2),
            Some(HIGHEST_BITRATE)
        );
    }

    #[test]
    fn a_local_controller_uses_the_same_remote_estimates_with_or_without_a_layer() {
        for local_video in [true, false] {
            let now = Instant::now();
            let mut flow = Flow::new();
            if local_video {
                flow.seat("mac", false, true, now);
            }
            let control = Some("mac");
            flow.seat("tablet", false, false, now);
            flow.seat("phone", false, false, now);
            assert_eq!(flow.rate("tablet", 12_000_000, control, now), None);
            assert_eq!(flow.rate("phone", 2_000_000, control, now), None);
            assert_eq!(flow.steer(control, now), Some(2_000_000));
            assert_eq!(
                flow.steer(Some("tablet"), now + STEER_EVERY),
                Some(12_000_000)
            );
            flow.leave("phone");
            assert_eq!(
                flow.rate("tablet", 1_000_000, control, now),
                Some(1_000_000)
            );
        }
    }

    #[test]
    fn a_slow_observer_does_not_set_the_active_controllers_transport_rate() {
        let now = Instant::now();
        let mut flow = flow_with(&["controller", "observer"], now);
        let control = Some("controller");
        assert_eq!(flow.rate("controller", 20_000_000, control, now), None);
        assert_eq!(flow.rate("observer", 750_000, control, now), None);
        assert_eq!(flow.steer(control, now), Some(20_000_000));
        assert_eq!(
            flow.steer(Some("observer"), now + STEER_EVERY),
            Some(750_000)
        );
        flow.leave("observer");
        assert_eq!(flow.steer(None, now + STEER_EVERY * 2), Some(20_000_000));
    }

    fn picture(kind: FrameKind) -> Encoded {
        Encoded {
            codec: Codec::H264,
            detail: None,
            kind,
            mark: None,
            region: None,
            data: Bytes::from_static(b"picture"),
        }
    }

    #[test]
    fn a_cached_key_must_reach_a_joining_decoder_before_an_anchor_can_replace_it() {
        let now = Instant::now();
        for committed in [false, true] {
            let mut flow = flow_with(&["controller"], now);
            let mut key = picture(FrameKind::Key);
            key.mark = Some(11);
            flow.broadcast(1, key, now, none, |_, _, _| true);
            if committed {
                flow.ack("controller", 1, now);
                assert_eq!(flow.held(), [11]);
            }
            flow.seat("phone", true, false, now);
            flow.start(now, |_, _, _| true);
            if committed {
                assert_eq!(
                    send(&mut flow, 2, FrameKind::Anchor, now).to,
                    ["controller"]
                );
            } else {
                flow.ack("controller", 1, now);
                assert!(!flow.has_held());
            }
            flow.ack("phone", 1, after(now, 30));
            if !committed {
                assert_eq!(flow.held(), [11]);
            }
            assert_eq!(
                send(&mut flow, 3, FrameKind::Anchor, after(now, 30)).to,
                ["controller", "phone"]
            );
        }
    }

    #[test]
    fn a_fresh_key_is_shared_once_with_each_new_decoder_and_acknowledged_independently() {
        let now = Instant::now();
        let mut flow = flow_with(&["controller"], now);
        let sent = std::cell::RefCell::new(Vec::new());
        let send_picture = |viewer: &str, codec, message: Bytes| {
            assert_eq!(codec, Codec::H264);
            sent.borrow_mut().push((viewer.to_owned(), message));
            true
        };
        flow.broadcast(1, picture(FrameKind::Key), now, none, send_picture);
        flow.ack("controller", 1, now);
        flow.seat("fast", true, false, now);
        flow.seat("stalled", true, false, now);
        assert_eq!(flow.start(now, send_picture), None);
        assert_eq!(flow.start(now, send_picture), None);
        let mut messages = sent.into_inner();
        messages.sort();
        assert_eq!(messages.len(), 3);
        for ((actual, frame), expected) in messages.iter().zip(["controller", "fast", "stalled"]) {
            assert_eq!(actual, expected);
            assert_eq!(frame.as_ptr(), messages[0].1.as_ptr());
            assert_eq!(Frame::decode(frame).unwrap().id, 1);
        }
        flow.ack("fast", 1, now);
        assert_eq!(flow.hopeless(now + HOPELESS), ["stalled"]);
        assert_eq!(
            send(&mut flow, 2, FrameKind::Delta, now + HOPELESS).to,
            ["controller", "fast"]
        );
    }

    #[test]
    fn an_old_or_superseded_picture_never_starts_a_decoder() {
        let now = Instant::now();
        let fresh = || {
            let mut flow = flow_with(&["controller"], now);
            flow.broadcast(1, picture(FrameKind::Key), now, none, |_, _, _| true);
            flow
        };
        let start = |mut flow: Flow, at| {
            flow.seat("reader", true, false, at);
            flow.start(at, |_, _, _| panic!("stale picture"))
        };
        assert_eq!(start(fresh(), now + FRESH_FOR), Some(Ask::Keyframe));
        for kind in [FrameKind::Delta, FrameKind::Anchor] {
            let mut flow = fresh();
            flow.broadcast(2, picture(kind), now, none, |_, _, _| true);
            assert_eq!(start(flow, now), Some(Ask::Keyframe));
        }
        let mut stopped = fresh();
        stopped.stopped();
        assert_eq!(start(stopped, now), Some(Ask::Keyframe));
        let mut changed = fresh();
        changed.keyframe_asked(now);
        assert_eq!(start(changed, now), None);
        let mut alone = fresh();
        alone.leave("controller");
        assert_eq!(start(alone, now), Some(Ask::Keyframe));
    }

    #[test]
    fn a_failed_join_needs_a_new_key_before_the_next_delta() {
        let now = Instant::now();
        let mut flow = flow_with(&["controller"], now);
        flow.broadcast(1, picture(FrameKind::Key), now, none, |_, _, _| true);
        flow.seat("phone", true, false, now);
        assert_eq!(flow.start(now, |_, _, _| false), Some(Ask::Keyframe));
        assert_eq!(send(&mut flow, 2, FrameKind::Delta, now).to, ["controller"]);
        assert_eq!(
            send(&mut flow, 3, FrameKind::Key, now).to,
            ["controller", "phone"]
        );
    }

    #[test]
    fn a_burst_of_joins_shares_one_request_and_retries_if_the_encoder_never_answers() {
        let start = Instant::now();
        let mut flow = flow_with(&["controller"], start);
        send(&mut flow, 1, FrameKind::Key, start);
        flow.ack("controller", 1, start);
        flow.seat("first", true, false, start);
        assert_eq!(flow.ask(start, none), None);
        let later = after(start, 100);
        assert_eq!(flow.start(later, |_, _, _| false), Some(Ask::Keyframe));
        flow.seat("second", true, false, later);
        assert_eq!(flow.start(after(later, 200), |_, _, _| false), None);
        assert_eq!(flow.ask(after(later, 200), none), None);
        assert_eq!(flow.ask(later + KEYFRAME_FLOOR, none), Some(Ask::Keyframe));
        assert_eq!(
            send(&mut flow, 2, FrameKind::Delta, later + KEYFRAME_FLOOR).to,
            ["controller"]
        );
        assert_eq!(
            send(&mut flow, 3, FrameKind::Key, later + KEYFRAME_FLOOR).to,
            ["controller", "first", "second"]
        );
    }

    #[test]
    fn a_new_viewer_starts_at_a_key_frame() {
        let now = Instant::now();
        let mut flow = flow_with(&["a"], now);
        let waiting = send(&mut flow, 1, FrameKind::Delta, now);
        assert_eq!(waiting.to, Vec::<String>::new());
        assert_eq!(waiting.ask, Some(Ask::Keyframe));
        assert_eq!(
            send(&mut flow, 2, FrameKind::Anchor, now).to,
            Vec::<String>::new()
        );
        assert_eq!(send(&mut flow, 3, FrameKind::Key, now).to, ["a"]);
        assert_eq!(send(&mut flow, 4, FrameKind::Delta, now).to, ["a"]);
    }

    #[test]
    fn a_late_viewer_misses_frames_and_goes_on_at_an_anchor_while_the_other_takes_each() {
        let (mut flow, now) = slow_and_fast(Some(1), true);
        assert_eq!(flow.ask(after(now, 950), none), Some(Ask::Recover));
        assert_eq!(flow.ask(after(now, 960), none), None);
        assert_eq!(
            send(&mut flow, 7, FrameKind::Delta, after(now, 960)).to,
            ["fast"]
        );
        assert_eq!(
            send(&mut flow, 8, FrameKind::Anchor, after(now, 970)).to,
            ["fast", "slow"]
        );
        assert_eq!(
            send(&mut flow, 9, FrameKind::Delta, after(now, 980)).to,
            ["fast", "slow"]
        );
    }

    #[test]
    fn a_busy_encoder_keeps_only_recent_confirmed_references() {
        let now = Instant::now();
        let mut flow = flow_with(&["phone"], now);
        let end = MOST_READY_MARKS as u32 + 5;
        for id in 1..=end {
            let kind = if id == 1 {
                FrameKind::Key
            } else {
                FrameKind::Delta
            };
            flow.frame(id, kind, Some(u64::from(id)), 100, now, none);
            flow.ack("phone", id, now);
        }
        assert!(flow.has_held());
        assert_eq!(flow.held(), (6..=u64::from(end)).collect::<Vec<_>>());
        assert!(!flow.has_held());
        flow.frame(end + 1, FrameKind::Delta, Some(99), 100, now, none);
        flow.ack("phone", end + 1, now);
        flow.stopped();
        assert!(!flow.has_held());
    }

    #[test]
    fn an_unsent_keyframe_request_is_reconsidered_for_the_current_audience() {
        let now = Instant::now();
        let mut flow = flow_with(&["phone"], now);
        let request = flow.start(now, |_, _, _| false).unwrap();
        assert_eq!(request, Ask::Keyframe);
        flow.unsent(request);
        let retry = flow.ask(after(now, 20), none).unwrap();
        assert_eq!(retry, request);
        flow.unsent(retry);
        flow.leave("phone");
        assert_eq!(flow.ask(after(now, 30), none), None);
    }

    #[test]
    fn a_mark_is_held_once_each_viewer_that_took_its_frame_said_so_and_never_after_a_miss() {
        let now = Instant::now();
        let mut flow = flow_with(&["a", "b"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.frame(2, FrameKind::Delta, Some(20), 100, now, none);
        for viewer in ["a", "b"] {
            flow.ack(viewer, 1, now);
        }
        flow.ack("a", 2, now);
        assert_eq!(flow.held(), Vec::<u64>::new());
        flow.ack("b", 2, now);
        assert_eq!(flow.held(), [20]);
        let full = |viewer: &str| if viewer == "b" { QUEUED_MOST } else { 0 };
        flow.frame(3, FrameKind::Delta, Some(30), 100, now, full);
        flow.ack("a", 3, now);
        flow.frame(4, FrameKind::Delta, Some(40), 100, now, none);
        flow.ack("a", 4, now);
        flow.ack("b", 4, now);
        assert_eq!(flow.held(), Vec::<u64>::new());
    }

    #[test]
    fn a_lost_frame_breaks_its_viewers_stream_and_mark() {
        let now = Instant::now();
        let mut flow = flow_with(&["a", "b"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.frame(2, FrameKind::Delta, Some(20), 100, now, none);
        flow.lost("a", 2, now);
        flow.ack("b", 1, now);
        flow.ack("b", 2, now);
        assert_eq!(flow.held(), Vec::<u64>::new());
        assert_eq!(send(&mut flow, 3, FrameKind::Delta, now).to, ["b"]);
        assert_eq!(flow.ask(now, none), None);
        flow.ack("a", 1, now);
        assert_eq!(send(&mut flow, 4, FrameKind::Anchor, now).to, ["a", "b"]);
    }

    #[test]
    fn an_acknowledgement_shows_that_the_frames_before_it_did_not_arrive() {
        let now = Instant::now();
        let mut flow = flow_with(&["phone"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.ack("phone", 1, after(now, 20));
        flow.frame(2, FrameKind::Delta, Some(20), 100, after(now, 30), none);
        for id in [3, 4] {
            send(&mut flow, id, FrameKind::Delta, after(now, 40));
        }
        flow.ack("phone", 3, after(now, 60));
        let next = send(&mut flow, 5, FrameKind::Delta, after(now, 70));
        assert_eq!(
            next.to,
            Vec::<String>::new(),
            "the viewer cannot decode after the lost frame"
        );
        assert_eq!(next.ask, Some(Ask::Recover));
        flow.ack("phone", 4, after(now, 80));
        assert_eq!(flow.held(), Vec::<u64>::new());
    }

    #[test]
    fn a_viewer_that_takes_nothing_for_long_goes() {
        let now = Instant::now();
        let mut flow = flow_with(&["gone", "here"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.ack("here", 1, after(now, 10));
        assert_eq!(flow.hopeless(now + HOPELESS), ["gone"]);
        assert_eq!(
            send(&mut flow, 2, FrameKind::Delta, now + HOPELESS).to,
            ["here"]
        );
    }

    #[test]
    fn a_delivered_keyframe_cannot_hide_the_next_slowdown() {
        let now = Instant::now();
        let mut flow = flow_with(&["phone"], now);
        // At the initial target this keyframe would occupy the link for a
        // second. Its actual acknowledgement clears that estimate.
        flow.frame(1, FrameKind::Key, None, 1_000_000, now, none);
        flow.ack("phone", 1, after(now, 100));
        send(&mut flow, 2, FrameKind::Delta, after(now, 110));
        flow.ack("phone", 2, after(now, 130));

        flow.frame(3, FrameKind::Delta, None, 60_000, after(now, 150), none);
        flow.ack("phone", 3, after(now, 350));
        assert!(
            flow.steer(Some("phone"), after(now, 350))
                .is_some_and(|rate| rate < FIRST_BITRATE)
        );
    }

    #[test]
    fn the_delivery_ceiling_only_applies_while_video_is_backed_up() {
        for pending in [false, true] {
            let now = Instant::now();
            let mut flow = flow_with(&["phone"], now);
            flow.frame(1, FrameKind::Key, None, 60_000, now, none);
            if pending {
                send(&mut flow, 2, FrameKind::Delta, after(now, 50));
            }
            flow.ack("phone", 1, after(now, 200));
            // The same late frame warrants a normal cut once drained.
            // With a backlog, follow measured delivery (2.4 Mbit/s) at 85%.
            let rate = if pending { 2_040_000 } else { 6_400_000 };
            assert_eq!(flow.steer(Some("phone"), after(now, 210)), Some(rate));
        }
    }

    #[test]
    fn a_normal_round_trip_after_a_stall_does_not_keep_the_delivery_ceiling() {
        let now = Instant::now();
        let mut flow = flow_with(&["phone"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.ack("phone", 1, after(now, 80));
        send(&mut flow, 2, FrameKind::Delta, after(now, 100));
        flow.ack("phone", 2, after(now, 180));

        flow.frame(3, FrameKind::Delta, None, 60_000, after(now, 200), none);
        flow.ack("phone", 3, after(now, 420));
        send(&mut flow, 4, FrameKind::Delta, after(now, 430));
        // The last update is still inside the measured 80 ms round trip.
        // Respond to the earlier queue spike without treating it as ongoing.
        assert_eq!(
            flow.steer(Some("phone"), after(now, 490)),
            Some(FIRST_BITRATE / 5 * 4)
        );
    }

    #[test]
    fn a_small_update_after_idle_cannot_measure_link_capacity() {
        let now = Instant::now();
        let mut flow = flow_with(&["phone"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.ack("phone", 1, after(now, 20));
        send(&mut flow, 2, FrameKind::Delta, after(now, 30));
        flow.ack("phone", 2, after(now, 50));

        send(&mut flow, 3, FrameKind::Delta, after(now, 1000));
        flow.ack("phone", 3, after(now, 1100));
        // Keep the delay response, without equating 100 bytes in 100 ms
        // with a link that can only deliver 8 kbit/s.
        assert_eq!(
            flow.steer(Some("phone"), after(now, 1100)),
            Some(FIRST_BITRATE / 5 * 4)
        );
        send(&mut flow, 4, FrameKind::Delta, after(now, 1200));
        assert_eq!(flow.steer(Some("phone"), after(now, 1400)), None);
    }

    #[test]
    fn a_link_slower_than_the_stream_cuts_the_bitrate_once_and_a_faster_one_raises_it() {
        let now = Instant::now();
        let mut flow = flow_with(&["a"], now);
        send(&mut flow, 1, FrameKind::Key, now);
        flow.ack("a", 1, after(now, 20));
        let every = Duration::from_millis(33);
        let round = Duration::from_millis(20);
        let slower = Link {
            viewer: "a",
            rate: 7_600_000,
            round,
        };
        let start = after(now, 33);
        let mut acks = stream(&mut flow, &[slower], 2..=61, 33_000, every, start);
        let sent = start + every * 59;
        let cut = FIRST_BITRATE / 5 * 4;
        assert_eq!(flow.steer(Some("a"), sent), Some(cut));
        let end = ack_until(&mut flow, &mut acks, None).unwrap();
        assert_eq!(flow.steer(Some("a"), end.max(sent + STEER_EVERY)), None);
        let faster = Link {
            viewer: "a",
            rate: 50_000_000,
            round,
        };
        let mut acks = stream(
            &mut flow,
            &[faster],
            62..=63,
            33_000,
            every,
            end + RISE_AFTER,
        );
        let calm = ack_until(&mut flow, &mut acks, None).unwrap();
        assert_eq!(flow.steer(Some("a"), calm), Some(cut + cut / 16));
    }
}
