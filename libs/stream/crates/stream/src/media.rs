use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use bytes::{BufMut, Bytes, BytesMut};
use reed_solomon_simd::{ReedSolomonDecoder, ReedSolomonEncoder};

use crate::viewer;

pub const SHARD: u8 = 0x01;
pub const REPORT: u8 = 0x02;
pub const SOUND: u8 = 0x03;
pub const REPORT_EVERY: Duration = Duration::from_millis(5);
const SHARD_HEADER: usize = 1 + 2 + 2 + 2 + 2 + 2 + 4;
const REPORT_HEADER: usize = 1 + 2 + 1;
const ENTRY_HEADER: usize = 2 + 1 + 2;
const COMPLETE: u8 = 0;
const LOST: u8 = 1;
const MISSING: u8 = 2;
const REPORT_MARGIN: Duration = Duration::from_millis(250);
const LOSSY_FOR: Duration = Duration::from_millis(400);
const RECENT_LOSS: Duration = Duration::from_secs(10);
const LEAST_PARITY: f64 = 0.1;
const MOST_PARITY: f64 = 0.5;
const LEAST_WAIT: Duration = Duration::from_millis(33);
const WAIT_MARGIN: Duration = Duration::from_millis(10);
const LONGEST_FRAME: Duration = Duration::from_secs(4);
const QUIET: Duration = Duration::from_millis(3);
const QUIET_GAPS: u32 = 2;
const MOST_SHARDS: usize = 32_768;
pub const MOST_FRAME_BYTES: usize = 8 * 1024 * 1024;
const MOST_HELD: usize = 32 * 1024 * 1024;
const MOST_LISTED: usize = 1024;
const MOST_FRAMES: u64 = 512;
const PACKET_BYTES: usize = 40;

fn frame_wait(rtt: Duration) -> Duration {
    (rtt * 3 / 2 + WAIT_MARGIN).max(LEAST_WAIT)
}

pub fn route(datagram: &[u8]) -> Option<(u8, u16)> {
    let kind = *datagram.first()?;
    let flow = u16::from_be_bytes(datagram.get(1..3)?.try_into().ok()?);
    Some((kind, flow))
}

// One Opus packet fits in a single datagram. It has its own clock and
// must not advance the video sequence or trigger shard retransmission.
pub fn sound(flow: u16, message: &[u8]) -> Bytes {
    let mut packet = BytesMut::with_capacity(3 + message.len());
    packet.put_u8(SOUND);
    packet.put_u16(flow);
    packet.put_slice(message);
    packet.freeze()
}

pub fn take_sound(flow: u16, datagram: &Bytes) -> Option<Bytes> {
    if route(datagram) != Some((SOUND, flow)) {
        return None;
    }
    let message = datagram.slice(3..);
    crate::sound::Packet::decode(&message)?;
    Some(message)
}

pub fn frame_id(message: &[u8]) -> Option<u32> {
    if message.first() != Some(&viewer::FRAME) {
        return None;
    }
    Some(u32::from_be_bytes(message.get(1..5)?.try_into().ok()?))
}

pub fn greeting(flow: u16) -> Bytes {
    let mut report = BytesMut::with_capacity(REPORT_HEADER);
    report.put_u8(REPORT);
    report.put_u16(flow);
    report.put_u8(0);
    report.freeze()
}

#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub rtt: Duration,
    pub pacing: u64,
    pub ahead: usize,
}

pub struct Packer {
    flow: u16,
    next: u16,
    frames: VecDeque<Packed>,
    again: VecDeque<Again>,
    protection: Protection,
    lost: Vec<u32>,
}

struct Packed {
    frame: u16,
    id: Option<u32>,
    starts_over: bool,
    queued_at: Instant,
    deadline: Instant,
    answer: Duration,
    shards: Vec<Bytes>,
    first_sent_at: Instant,
    sent_at: Vec<Instant>,
    last_sent_at: Option<Instant>,
    recoveries: usize,
    rest: Rest,
    told: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rest {
    Waits,
    Dropped,
    Passed,
}

impl Packed {
    fn supersede(&mut self) {
        self.rest = Rest::Passed;
        self.shards = Vec::new();
        self.sent_at = Vec::new();
    }

    // A frame can still arrive intact if only redundant shards were left.
    fn report_shortfall(&mut self, lost: &mut Vec<u32>) {
        if self.unsent().len() > self.recoveries && !self.told {
            self.told = true;
            lost.extend(self.id);
        }
    }

    fn forget_at(&self) -> Instant {
        self.deadline
            .max(self.last_sent_at.unwrap_or(self.deadline))
            + self.answer
    }

    fn retry_until(&self, rtt: Duration) -> Instant {
        // Resending shard zero updates its individual timer, but the viewer
        // still gives up four seconds after the original transmission.
        let arrival = self.first_sent_at + LONGEST_FRAME.saturating_sub(rtt / 2);
        self.forget_at().min(arrival)
    }

    fn unsent(&self) -> &[Bytes] {
        if self.rest == Rest::Waits {
            &self.shards[self.sent_at.len()..]
        } else {
            &[]
        }
    }
}

struct Again {
    frame: u16,
    indices: VecDeque<usize>,
    asked_at: Instant,
    until: Instant,
}

impl Packer {
    pub fn new(flow: u16) -> Self {
        Self {
            flow,
            next: 0,
            frames: VecDeque::new(),
            again: VecDeque::new(),
            protection: Protection::default(),
            lost: Vec::new(),
        }
    }

    pub fn pack(&mut self, message: &[u8], datagram_bytes: usize, link: Link, now: Instant) {
        self.expire(now);
        let id = frame_id(message);
        if message.len() > MOST_FRAME_BYTES {
            self.lost.extend(id);
            return;
        }
        let starts_over = starts_over(message);
        if starts_over {
            for earlier in &mut self.frames {
                // Keep the id for late reports and loss accounting, but a
                // superseded frame can never be sent or retransmitted again.
                earlier.supersede();
            }
            self.again.clear();
        }
        let frame = self.next;
        self.next = self.next.wrapping_add(1);
        let room = datagram_bytes.saturating_sub(SHARD_HEADER) & !1;
        let originals = message.len().div_ceil(room.max(2)).clamp(1, MOST_SHARDS);
        let ahead = self.waiting_bytes().saturating_add(link.ahead);
        let shard_bytes = part_bytes(message.len(), originals);
        let packet_bytes = shard_bytes + SHARD_HEADER + PACKET_BYTES;
        let parity = self
            .protection
            .parity(originals, packet_bytes, link, ahead, now)
            .min(MOST_SHARDS - originals);
        // Only parity needs fixed-width input. Borrow the originals until the final
        // datagrams are built and pad only the short tail for Reed-Solomon.
        let piece = |index: usize| {
            let start = (index * shard_bytes).min(message.len());
            &message[start..(start + shard_bytes).min(message.len())]
        };
        // Keep the codec's output borrowed until the datagrams are built.
        let mut encoder = if parity == 0 {
            None
        } else {
            ReedSolomonEncoder::new(originals, parity, shard_bytes).ok()
        };
        let encoded = encoder.as_mut().and_then(|encoder| {
            for index in 0..originals {
                let bytes = piece(index);
                if bytes.len() == shard_bytes {
                    encoder.add_original_shard(bytes).ok()?;
                } else {
                    let mut padded = vec![0; shard_bytes];
                    padded[..bytes.len()].copy_from_slice(bytes);
                    encoder.add_original_shard(padded).ok()?;
                }
            }
            encoder.encode().ok()
        });
        let recoveries = if encoded.is_some() { parity } else { 0 };
        let count = |shards: usize| u16::try_from(shards).unwrap_or(u16::MAX);
        let header = Header {
            flow: self.flow,
            frame,
            index: 0,
            originals: count(originals),
            recoveries: count(recoveries),
            length: u32::try_from(message.len()).unwrap_or(u32::MAX),
        };
        let mut shards = Vec::with_capacity(originals + recoveries);
        let extra = encoded.iter().flat_map(|result| result.recovery_iter());
        for (index, bytes) in (0..originals).map(piece).chain(extra).enumerate() {
            let length = if recoveries == 0 {
                bytes.len()
            } else {
                shard_bytes
            };
            shards.push(
                Header {
                    index: count(index),
                    ..header
                }
                .shard(bytes, length),
            );
        }
        let own: usize = shards.iter().map(|shard| shard.len() + PACKET_BYTES).sum();
        let crossing = crossing(ahead.saturating_add(own), link.pacing);
        let deadline = now + (crossing + frame_wait(link.rtt)).min(LONGEST_FRAME);
        self.frames.push_back(Packed {
            frame,
            id,
            starts_over,
            queued_at: now,
            deadline,
            answer: frame_wait(link.rtt) + link.rtt + REPORT_MARGIN,
            shards,
            first_sent_at: now,
            sent_at: Vec::new(),
            last_sent_at: None,
            recoveries,
            rest: Rest::Waits,
            told: false,
        });
    }

    pub fn next(&mut self, now: Instant) -> Option<Bytes> {
        self.expire(now);
        if let Some(again) = self.again.front() {
            let packed = self
                .frames
                .iter()
                .find(|packed| packed.frame == again.frame)?;
            return packed.shards.get(*again.indices.front()?).cloned();
        }
        self.frames
            .iter()
            .find_map(|packed| packed.unsent().first().cloned())
    }

    pub fn sent(&mut self, now: Instant) {
        if let Some(again) = self.again.front_mut() {
            if let Some(packed) = self
                .frames
                .iter_mut()
                .find(|packed| packed.frame == again.frame)
                && let Some(index) = again.indices.pop_front()
            {
                packed.sent_at[index] = now;
                packed.last_sent_at = Some(now);
            }
            if again.indices.is_empty() {
                self.again.pop_front();
            }
            return;
        }
        if let Some(packed) = self
            .frames
            .iter_mut()
            .find(|packed| !packed.unsent().is_empty())
        {
            if packed.sent_at.is_empty() {
                packed.first_sent_at = now;
            }
            packed.sent_at.push(now);
            packed.last_sent_at = Some(now);
        }
    }

    pub fn wake(&self) -> Option<Instant> {
        let unsent = self
            .frames
            .iter()
            .filter(|packed| !packed.unsent().is_empty())
            .map(|packed| packed.deadline);
        let again = self.again.iter().map(|again| again.until);
        let forget = self.frames.iter().map(Packed::forget_at);
        unsent.chain(again).chain(forget).min()
    }

    pub fn waited(&self, now: Instant) -> Duration {
        let packed = self
            .frames
            .iter()
            .find(|packed| !packed.unsent().is_empty())
            .map(|packed| packed.queued_at);
        let again = self.again.front().map(|again| again.asked_at);
        packed
            .into_iter()
            .chain(again)
            .min()
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    pub fn report(&mut self, report: &[u8], now: Instant, rtt: Duration) {
        for entry in entries(report) {
            let Some(position) = self
                .frames
                .iter()
                .position(|packed| packed.frame == entry.frame)
            else {
                continue;
            };
            match entry.state {
                COMPLETE => {
                    self.protection.delivered(now);
                    if self.frames[position].starts_over {
                        for passed in self.frames.range_mut(..position) {
                            passed.told = true;
                        }
                    }
                    self.settle(position);
                }
                LOST => self.give_up(position, now),
                _ => self.resend(position, &entry.indices, now, rtt),
            }
        }
    }

    pub fn lost(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.lost)
    }

    pub fn end(&mut self) -> Vec<u32> {
        let unreported = self.frames.drain(..).filter(|packed| !packed.told);
        let lost = unreported
            .filter_map(|packed| packed.id)
            .collect::<Vec<_>>();
        self.again.clear();
        std::mem::take(&mut self.lost)
            .into_iter()
            .chain(lost)
            .collect()
    }

    fn resend(&mut self, position: usize, indices: &[usize], now: Instant, rtt: Duration) {
        let packed = &self.frames[position];
        if packed.rest == Rest::Passed {
            return;
        }
        let gone = |index: &usize| {
            packed
                .sent_at
                .get(*index)
                .is_some_and(|at| now >= *at + rtt)
        };
        let mut missing: VecDeque<usize> = if indices.is_empty() {
            (0..packed.sent_at.len()).filter(gone).collect()
        } else {
            indices.iter().copied().filter(gone).collect()
        };
        if missing.is_empty() {
            return;
        }
        // A whole frame can be thousands of shards. Deduplicate overlapping
        // requests once per report, preserving the viewer's request order.
        let mut pending = self
            .again
            .iter()
            .filter(|batch| batch.frame == packed.frame);
        if let [index] = indices {
            if pending.any(|batch| batch.indices.contains(index)) {
                return;
            }
        } else if !indices.is_empty() || !self.again.is_empty() {
            let mut queued = vec![false; packed.sent_at.len()];
            for batch in pending {
                for &index in &batch.indices {
                    queued[index] = true;
                }
            }
            missing.retain(|&index| !std::mem::replace(&mut queued[index], true));
            if missing.is_empty() {
                return;
            }
        }
        let fraction = missing.len() as f64 / packed.shards.len() as f64;
        self.protection.lost(fraction, now);
        let until = packed.retry_until(rtt).min(now + rtt);
        if packed.told || until <= now {
            return;
        }
        self.again.push_back(Again {
            frame: packed.frame,
            indices: missing,
            asked_at: now,
            until,
        });
    }

    fn give_up(&mut self, position: usize, now: Instant) {
        let Some(missed) = self.frames.remove(position) else {
            return;
        };
        if missed.rest == Rest::Waits {
            self.protection.lost(1.0, now);
        }
        if !missed.told {
            self.lost.extend(missed.id);
        }
        // No delta in this chain can be decoded after the viewer gives up
        // on its reference. Stop at a refresh or a gap in the video IDs,
        // which may be a switch to reliable delivery.
        let mut last = missed.frame;
        if missed.rest != Rest::Passed
            && let Some(mut id) = missed.id
        {
            for next in self.frames.range_mut(position..) {
                id = id.wrapping_add(1);
                if next.starts_over || next.id != Some(id) {
                    break;
                }
                // Keep delivery accounting for pictures already on the wire.
                next.report_shortfall(&mut self.lost);
                next.supersede();
                last = next.frame;
            }
        }
        let span = last.wrapping_sub(missed.frame);
        self.again
            .retain(|again| again.frame.wrapping_sub(missed.frame) > span);
    }

    fn settle(&mut self, position: usize) {
        if let Some(settled) = self.frames.remove(position) {
            self.again.retain(|again| again.frame != settled.frame);
        }
    }

    fn expire(&mut self, now: Instant) {
        for packed in &mut self.frames {
            if packed.unsent().is_empty() || packed.deadline > now {
                continue;
            }
            packed.report_shortfall(&mut self.lost);
            packed.rest = Rest::Dropped;
            if packed.told {
                self.again.retain(|again| again.frame != packed.frame);
            }
        }
        self.again.retain(|again| again.until > now);
        let lost = &mut self.lost;
        self.frames.retain(|packed| {
            let overdue = now >= packed.forget_at();
            if overdue && !packed.told {
                lost.extend(packed.id);
            }
            !overdue
        });
    }

    fn waiting_bytes(&self) -> usize {
        let unsent = self.frames.iter().flat_map(Packed::unsent);
        let again = self
            .again
            .iter()
            .filter_map(|batch| {
                let frame = self
                    .frames
                    .iter()
                    .find(|packed| packed.frame == batch.frame)?;
                Some(batch.indices.iter().map(|&index| &frame.shards[index]))
            })
            .flatten();
        unsent
            .chain(again)
            .map(|shard| shard.len() + PACKET_BYTES)
            .sum()
    }
}

fn crossing(bytes: usize, pacing: u64) -> Duration {
    let bits = u64::try_from(bytes).unwrap_or(u64::MAX).saturating_mul(8);
    Duration::from_micros(bits.saturating_mul(1_000_000) / pacing.max(1))
}

/// `reed_solomon_simd` accepts only shards of an even number of bytes.
fn part_bytes(length: usize, originals: usize) -> usize {
    (length.div_ceil(originals.max(1)) + 1) & !1
}

#[derive(Default)]
struct Protection {
    lossy_until: Option<Instant>,
    loss: f64,
}

impl Protection {
    fn parity(
        &self,
        originals: usize,
        packet_bytes: usize,
        link: Link,
        ahead: usize,
        now: Instant,
    ) -> usize {
        if self.lossy_until.is_some_and(|until| now < until) {
            let ratio = (2.0 * self.loss).clamp(LEAST_PARITY, MOST_PARITY);
            let parity = (originals as f64 * ratio).ceil() as usize;
            return parity.clamp(1, MOST_SHARDS);
        }

        // A repair packet is at most 10% overhead only from ten originals up.
        if originals < 10 || link.rtt < LEAST_WAIT || link.pacing == 0 {
            return 0;
        }
        if originals >= 20 {
            return if crossing(ahead, link.pacing) < LEAST_WAIT / 2 {
                originals / 10
            } else {
                0
            };
        }

        // Between bursts of loss, cover one missing packet if the entire
        // update can leave within half an interactive frame interval.
        let recent = self
            .lossy_until
            .is_some_and(|until| now < until + RECENT_LOSS);
        let total = ahead.saturating_add(packet_bytes * (originals + 1));
        usize::from(recent && crossing(total, link.pacing) <= crate::Pace::Acting.frame_time() / 2)
    }

    fn lost(&mut self, fraction: f64, now: Instant) {
        self.loss = 0.2f64.mul_add(fraction.clamp(0.0, 1.0), 0.8 * self.loss);
        self.lossy_until = Some(now + LOSSY_FOR);
    }

    fn delivered(&mut self, _now: Instant) {
        self.loss *= 0.98;
    }
}

#[derive(Clone, Copy)]
struct Header {
    flow: u16,
    frame: u16,
    index: u16,
    originals: u16,
    recoveries: u16,
    length: u32,
}

impl Header {
    fn shard(&self, piece: &[u8], length: usize) -> Bytes {
        let mut shard = BytesMut::with_capacity(SHARD_HEADER + length);
        shard.put_u8(SHARD);
        shard.put_u16(self.flow);
        shard.put_u16(self.frame);
        shard.put_u16(self.index);
        shard.put_u16(self.originals);
        shard.put_u16(self.recoveries);
        shard.put_u32(self.length);
        shard.put_slice(piece);
        shard.resize(SHARD_HEADER + length, 0);
        shard.freeze()
    }

    fn read(datagram: &[u8]) -> Option<(Self, &[u8])> {
        let field = |at: usize| -> Option<u16> {
            Some(u16::from_be_bytes(
                datagram.get(at..at + 2)?.try_into().ok()?,
            ))
        };
        if *datagram.first()? != SHARD {
            return None;
        }
        let header = Self {
            flow: field(1)?,
            frame: field(3)?,
            index: field(5)?,
            originals: field(7)?,
            recoveries: field(9)?,
            length: u32::from_be_bytes(datagram.get(11..15)?.try_into().ok()?),
        };
        let piece = &datagram[SHARD_HEADER..];
        let originals = usize::from(header.originals);
        let shards = originals + usize::from(header.recoveries);
        let length = usize::try_from(header.length).ok()?;
        if length > MOST_FRAME_BYTES || originals == 0 {
            return None;
        }
        let size = part_bytes(length, originals);
        let expected = if header.recoveries == 0 {
            length
                .saturating_sub(usize::from(header.index).saturating_mul(size))
                .min(size)
        } else {
            size
        };
        let valid = shards <= MOST_SHARDS
            && usize::from(header.index) < shards
            && originals <= length.div_ceil(2).max(1)
            && piece.len() == expected;
        valid.then_some((header, piece))
    }

    fn length(&self) -> usize {
        usize::try_from(self.length).unwrap_or(usize::MAX)
    }
}

pub struct Unpacker {
    flow: u16,
    frames: BTreeMap<u64, Assembly>,
    next: Option<u64>,
    newest: Option<u64>,
    asked_absent: BTreeMap<u64, Instant>,
    finished: VecDeque<(u64, u8)>,
    held: usize,
    spacing: Duration,
    rtt: Duration,
}

struct Assembly {
    originals: usize,
    recoveries: usize,
    length: usize,
    shards: Vec<Option<Bytes>>,
    bytes: usize,
    arrived: usize,
    first_at: Instant,
    last_at: Instant,
    highest: usize,
    widest: Duration,
    asked_at: Option<Instant>,
    whole: Option<Bytes>,
}

impl Assembly {
    fn new(header: &Header, now: Instant) -> Self {
        Self {
            originals: usize::from(header.originals),
            recoveries: usize::from(header.recoveries),
            length: header.length(),
            shards: vec![None; Self::slots(header)],
            bytes: 0,
            arrived: 0,
            first_at: now,
            last_at: now,
            highest: usize::from(header.index),
            widest: Duration::ZERO,
            asked_at: None,
            whole: None,
        }
    }

    fn slots(header: &Header) -> usize {
        usize::from(header.originals) + usize::from(header.recoveries)
    }

    fn cost(header: &Header) -> usize {
        Self::slots(header) * size_of::<Option<Bytes>>()
    }

    fn held(&self) -> usize {
        self.whole.as_ref().map_or_else(
            || self.shards.len() * size_of::<Option<Bytes>>() + self.bytes,
            Bytes::len,
        )
    }

    fn of(&self, header: &Header) -> bool {
        self.originals == usize::from(header.originals)
            && self.recoveries == usize::from(header.recoveries)
            && self.length == header.length()
    }

    fn take(&mut self, index: usize, piece: Bytes, now: Instant, rtt: Duration) {
        if self.whole.is_some() {
            return;
        }
        let Some(slot) = self.shards.get_mut(index) else {
            return;
        };
        if slot.is_some() {
            return;
        }
        self.bytes += piece.len();
        *slot = Some(piece);
        let resent = self.asked_at.is_some_and(|at| now >= at + rtt);
        if self.arrived > 0 && index > self.highest && !resent {
            self.widest = self.widest.max(now.saturating_duration_since(self.last_at));
        }
        self.highest = self.highest.max(index);
        self.arrived += 1;
        self.last_at = now;
        if self.arrived < self.originals {
            return;
        }
        self.whole = self.assemble();
        if self.whole.is_some() {
            self.shards = Vec::new();
            self.bytes = 0;
        }
    }

    fn assemble(&self) -> Option<Bytes> {
        let (originals, parity) = self.shards.split_at(self.originals);
        if let [Some(only)] = originals {
            return Some(only.slice(..self.length));
        }

        let mut decoder;
        let restored = if originals.iter().all(Option::is_some) {
            None
        } else {
            let width = part_bytes(self.length, self.originals);
            decoder = ReedSolomonDecoder::new(self.originals, self.recoveries, width).ok()?;
            for (index, shard) in originals.iter().enumerate() {
                if let Some(shard) = shard {
                    decoder.add_original_shard(index, shard).ok()?;
                }
            }
            for (index, shard) in parity.iter().enumerate() {
                if let Some(shard) = shard {
                    decoder.add_recovery_shard(index, shard).ok()?;
                }
            }
            Some(decoder.decode().ok()?)
        };

        let mut whole = BytesMut::with_capacity(self.length);
        for (index, shard) in originals.iter().enumerate() {
            let piece = shard
                .as_deref()
                .or_else(|| restored.as_ref()?.restored_original(index))?;
            // Appending padding before truncating can double the buffer.
            let take = piece.len().min(self.length - whole.len());
            whole.put_slice(&piece[..take]);
        }
        Some(whole.freeze())
    }

    fn packet_time(&self) -> Duration {
        // Limit how much a single stalled packet can extend the deadline.
        let gaps = u32::try_from(self.arrived.saturating_sub(1)).unwrap_or(u32::MAX);
        self.last_at
            .saturating_duration_since(self.first_at)
            .checked_div(gaps)
            .unwrap_or_default()
            .min(LEAST_WAIT - WAIT_MARGIN)
    }

    fn quiet(&self, spacing: Duration, rtt: Duration) -> Duration {
        let quiet = (self.widest.max(spacing) * QUIET_GAPS).max(QUIET);
        // Leave room for the reply even if an earlier picture was delayed.
        let budget = frame_wait(rtt).saturating_sub(rtt + WAIT_MARGIN);
        quiet.min(budget.max(self.packet_time()).max(QUIET))
    }

    fn timeout(&self, rtt: Duration) -> Duration {
        // On narrow links, allow one packet interval before asking and one
        // to carry the reply. Repeated requests never restart this timer.
        frame_wait(rtt).max(rtt + self.packet_time() * 2 + WAIT_MARGIN)
    }
}

// Queue only final outcomes. A gap can close between ticks, so describe
// missing shards directly from the assembly when a report has room for them.
struct Report {
    flow: u16,
    room: usize,
    bytes: BytesMut,
}

impl Report {
    fn new(flow: u16, room: usize) -> Self {
        Self {
            flow,
            room,
            bytes: BytesMut::new(),
        }
    }

    fn add(&mut self, frame: u64, state: u8, partial: Option<&Assembly>) -> bool {
        let start = self.bytes.len().max(REPORT_HEADER);
        let header = start + ENTRY_HEADER;
        if header > self.room || self.bytes.get(REPORT_HEADER - 1) == Some(&u8::MAX) {
            return false;
        }
        let fit = ((self.room - header) / 2).min(MOST_LISTED);
        if partial.is_some() && fit == 0 {
            return false;
        }
        if self.bytes.is_empty() {
            self.bytes.reserve(self.room);
            self.bytes.put_u8(REPORT);
            self.bytes.put_u16(self.flow);
            self.bytes.put_u8(0);
        }
        self.bytes[REPORT_HEADER - 1] += 1;
        self.bytes.put_u16(frame as u16);
        self.bytes.put_u8(state);
        self.bytes.put_u16(0);
        if let Some(assembly) = partial {
            let missing = assembly.shards[..assembly.originals]
                .iter()
                .enumerate()
                .filter(|(_, shard)| shard.is_none())
                .take(fit);
            for (index, _) in missing {
                self.bytes.put_u16(index as u16);
            }
            let listed = (self.bytes.len() - header) / 2;
            self.bytes[header - 2..header].copy_from_slice(&(listed as u16).to_be_bytes());
        }
        true
    }

    fn finish(self) -> Option<Bytes> {
        (!self.bytes.is_empty()).then(|| self.bytes.freeze())
    }
}

impl Unpacker {
    pub fn new(flow: u16) -> Self {
        Self {
            flow,
            frames: BTreeMap::new(),
            next: None,
            newest: None,
            asked_absent: BTreeMap::new(),
            finished: VecDeque::new(),
            held: 0,
            spacing: Duration::ZERO,
            rtt: Duration::ZERO,
        }
    }

    pub fn shard(&mut self, datagram: &Bytes, now: Instant) -> Vec<Bytes> {
        let Some((header, piece)) = Header::read(datagram) else {
            return Vec::new();
        };
        if header.flow != self.flow {
            return Vec::new();
        }
        let frame = self.unwrap(header.frame);
        let next = *self.next.get_or_insert(frame);
        if frame < next {
            return Vec::new();
        }
        let mut handed = Vec::new();
        if frame - next >= MOST_FRAMES {
            for (earlier, assembly) in std::mem::take(&mut self.frames) {
                match assembly.whole {
                    Some(whole) => handed.push(whole),
                    None => self.finished.push_back((earlier, LOST)),
                }
            }
            self.held = 0;
            self.next = Some(frame);
        }
        if !self.frames.contains_key(&frame) {
            let cost = Assembly::cost(&header);
            if self.held + cost > MOST_HELD {
                return handed;
            }
            self.held += cost;
            self.frames.insert(frame, Assembly::new(&header, now));
        }
        let Some(assembly) = self.frames.get_mut(&frame) else {
            return handed;
        };
        if !assembly.of(&header) || self.held + piece.len() > MOST_HELD {
            return handed;
        }
        let (held, whole) = (assembly.held(), assembly.whole.is_some());
        assembly.take(
            usize::from(header.index),
            datagram.slice(SHARD_HEADER..),
            now,
            self.rtt,
        );
        self.held = self.held - held + assembly.held();
        if !whole && assembly.whole.is_some() {
            self.finished.push_back((frame, COMPLETE));
            if assembly.arrived > 1 {
                self.spacing = assembly.widest.max(self.spacing * 7 / 8);
            }
            handed.extend(self.hand_on(now, None));
        }
        handed
    }

    pub fn idle(&self) -> bool {
        self.frames.is_empty() && self.finished.is_empty()
    }

    pub fn tick(
        &mut self,
        now: Instant,
        rtt: Duration,
        room: usize,
    ) -> (Vec<Bytes>, Option<Bytes>) {
        self.rtt = rtt;
        let handed = self.hand_on(now, Some(rtt));
        let mut report = Report::new(self.flow, room);
        while let Some(&(frame, state)) = self.finished.front()
            && report.add(frame, state, None)
        {
            self.finished.pop_front();
        }
        let newest = self.frames.keys().next_back().copied();
        for (&frame, assembly) in &mut self.frames {
            if assembly.whole.is_some() {
                continue;
            }
            let quiet = assembly.quiet(self.spacing, rtt);
            let later = newest.is_some_and(|newest| newest > frame);
            let still = now.saturating_duration_since(assembly.last_at) >= quiet;
            let asked = assembly
                .asked_at
                .is_some_and(|at| now.saturating_duration_since(at) < (rtt / 2).max(quiet));
            if (later || still) && !asked && report.add(frame, MISSING, Some(assembly)) {
                assembly.asked_at = Some(now);
            }
        }
        if let Some(next) = self.next {
            let ask_again = (rtt / 2).max(QUIET);
            self.asked_absent = self.asked_absent.split_off(&next);
            for absent in next..newest.unwrap_or(next) {
                let asked = self
                    .asked_absent
                    .get(&absent)
                    .is_some_and(|at| now.saturating_duration_since(*at) < ask_again);
                if !self.frames.contains_key(&absent) && !asked && report.add(absent, MISSING, None)
                {
                    self.asked_absent.insert(absent, now);
                }
            }
        }
        (handed, report.finish())
    }

    fn hand_on(&mut self, now: Instant, rtt: Option<Duration>) -> Vec<Bytes> {
        let mut handed = Vec::new();
        let starts = self
            .frames
            .iter()
            .rev()
            .find(|(_, assembly)| {
                assembly
                    .whole
                    .as_ref()
                    .is_some_and(|whole| starts_over(whole))
            })
            .map(|(frame, _)| *frame);
        while let Some(next) = self.next {
            let Some(newest) = self.frames.keys().next_back().copied() else {
                break;
            };
            if next > newest {
                break;
            }
            let ready = self
                .frames
                .get(&next)
                .is_some_and(|assembly| assembly.whole.is_some());
            let late = rtt.is_some_and(|rtt| {
                let since = |at: Instant| now.saturating_duration_since(at);
                match self.frames.get(&next) {
                    Some(assembly) => {
                        since(assembly.last_at) > assembly.timeout(rtt)
                            || since(assembly.first_at) > LONGEST_FRAME
                    }
                    None => self
                        .frames
                        .range(next..)
                        .next()
                        .is_some_and(|(_, later)| since(later.first_at) > frame_wait(rtt)),
                }
            });
            if ready {
                if let Some(whole) = self.remove(next).and_then(|assembly| assembly.whole) {
                    handed.push(whole);
                }
                self.next = Some(next + 1);
            } else if let Some(starts) = starts.filter(|starts| *starts > next) {
                for skipped in next..starts {
                    let whole = self
                        .remove(skipped)
                        .is_some_and(|assembly| assembly.whole.is_some());
                    if !whole {
                        self.finished.push_back((skipped, LOST));
                    }
                }
                self.next = Some(starts);
            } else if late {
                self.remove(next);
                self.finished.push_back((next, LOST));
                self.next = Some(next + 1);
            } else {
                break;
            }
        }
        handed
    }

    fn remove(&mut self, frame: u64) -> Option<Assembly> {
        let assembly = self.frames.remove(&frame)?;
        self.held -= assembly.held();
        Some(assembly)
    }

    fn unwrap(&mut self, frame: u16) -> u64 {
        let Some(newest) = self.newest else {
            let first = (1 << 16) + u64::from(frame);
            self.newest = Some(first);
            return first;
        };
        let low = newest as u16;
        let ahead = frame.wrapping_sub(low);
        let unwrapped = if ahead < u16::MAX / 2 {
            newest + u64::from(ahead)
        } else {
            newest.saturating_sub(u64::from(low.wrapping_sub(frame)))
        };
        self.newest = Some(newest.max(unwrapped));
        unwrapped
    }
}

fn starts_over(message: &[u8]) -> bool {
    message.first() == Some(&viewer::FRAME)
        && message
            .get(5)
            .is_some_and(|flags| flags & (viewer::KEY | viewer::ANCHOR) != 0)
}

struct Entry {
    frame: u16,
    state: u8,
    indices: Vec<usize>,
}

fn entries(report: &[u8]) -> Vec<Entry> {
    let mut entries = Vec::new();
    if report.first() != Some(&REPORT) || report.len() < REPORT_HEADER {
        return entries;
    }
    let count = report[REPORT_HEADER - 1];
    let mut rest = &report[REPORT_HEADER..];
    for _ in 0..count {
        let Some(head) = rest.get(..ENTRY_HEADER) else {
            break;
        };
        let frame = u16::from_be_bytes([head[0], head[1]]);
        let state = head[2];
        let listed = usize::from(u16::from_be_bytes([head[3], head[4]]));
        let Some(list) = rest.get(ENTRY_HEADER..ENTRY_HEADER + 2 * listed) else {
            break;
        };
        let indices = list
            .as_chunks::<2>()
            .0
            .iter()
            .map(|index| usize::from(u16::from_be_bytes(*index)))
            .collect();
        entries.push(Entry {
            frame,
            state,
            indices,
        });
        rest = &rest[ENTRY_HEADER + 2 * listed..];
    }
    entries
}

#[derive(Debug, Default)]
pub struct Target {
    rate_adjust_factor: f64,
    frame_size_dev: f64,
}

const RATE_ADJUST_GAIN: f64 = 1.0 / 16.0;
const FRAME_SIZE_DEV_ALPHA: f64 = 1.0 / 64.0;

impl Target {
    pub fn frame(&mut self, bytes: usize, queued: Duration, period: Duration, bitrate: f64) {
        let period = period.as_secs_f64().max(0.001);
        let error = (queued.as_secs_f64() - period / 4.0) / period;
        self.rate_adjust_factor = error
            .mul_add(RATE_ADJUST_GAIN, self.rate_adjust_factor)
            .clamp(0.0, 0.5);
        let nominal = bitrate * period / 8.0;
        if nominal > 0.0 {
            let deviation = ((bytes as f64 - nominal) / nominal).max(0.0);
            self.frame_size_dev = FRAME_SIZE_DEV_ALPHA
                .mul_add(
                    deviation,
                    (1.0 - FRAME_SIZE_DEV_ALPHA) * self.frame_size_dev,
                )
                .min(0.2);
        }
    }

    pub fn bitrate(&self, carried: u64) -> u64 {
        (carried as f64 / (1.2 + self.rate_adjust_factor + self.frame_size_dev)) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATAGRAM: usize = 1162;
    const RTT: Duration = Duration::from_millis(20);
    const ROOM: usize = 1162;
    const FAST: Link = Link {
        rtt: RTT,
        pacing: 100_000_000,
        ahead: 0,
    };

    fn message(id: u32, bytes: usize, key: bool) -> Vec<u8> {
        let mut message = vec![viewer::FRAME];
        message.extend(id.to_be_bytes());
        message.extend([u8::from(key), 0]);
        message.extend((0..bytes).map(|byte| u8::try_from(byte % 251).unwrap()));
        message
    }

    fn after(now: Instant, millis: u64) -> Instant {
        now + Duration::from_millis(millis)
    }

    fn drain(packer: &mut Packer, now: Instant) -> Vec<Bytes> {
        let mut shards = Vec::new();
        while let Some(shard) = packer.next(now) {
            packer.sent(now);
            shards.push(shard);
        }
        shards
    }

    fn pack(packer: &mut Packer, message: &[u8], now: Instant) -> Vec<Bytes> {
        packer.pack(message, DATAGRAM, FAST, now);
        drain(packer, now)
    }

    fn states(report: &[u8], state: u8) -> Vec<u16> {
        entries(report)
            .iter()
            .filter(|entry| entry.state == state)
            .map(|entry| entry.frame)
            .collect()
    }

    #[test]
    fn shuffled_and_duplicated_shards_deliver_exactly_one_whole_frame() {
        let now = Instant::now();
        let header = message(1, 0, true).len();
        for count in 1..=6 {
            let boundary = count * (DATAGRAM - SHARD_HEADER);
            for length in boundary - 1..=boundary + 1 {
                let sent = message(1, length - header, true);
                let shards = pack(&mut Packer::new(7), &sent, now);
                assert!(shards.iter().all(|shard| shard.len() <= DATAGRAM));
                for cut in 0..shards.len() {
                    let mut unpacker = Unpacker::new(7);
                    let mut handed = Vec::new();
                    for shard in shards[cut..].iter().chain(&shards[..cut]).rev() {
                        handed.extend(unpacker.shard(shard, now));
                        handed.extend(unpacker.shard(shard, now));
                    }
                    assert_eq!(handed, [sent.as_slice()], "length {length}, cut {cut}");
                }
            }
        }
    }

    #[test]
    fn recovery_padding_does_not_grow_the_finished_picture() {
        let now = Instant::now();
        let link = Link {
            rtt: LEAST_WAIT,
            ..FAST
        };
        let sent = message(81, 131_066, false);
        let mut sender = Packer::new(1);
        sender.pack(&sent, DATAGRAM, link, now);
        let packets = drain(&mut sender, now);
        let originals = usize::from(Header::read(&packets[0]).unwrap().0.originals);
        assert!(packets.len() > originals);
        for omitted in [None, Some(0), Some(originals - 1)] {
            let mut receiver = Unpacker::new(1);
            let mut pictures = packets
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != omitted)
                .flat_map(|(_, p)| receiver.shard(p, now));
            let frame = pictures.next().unwrap();
            assert!(pictures.next().is_none());
            assert_eq!(frame.as_ref(), sent);
            assert_eq!(frame.try_into_mut().unwrap().capacity(), sent.len());
        }
    }

    #[test]
    fn a_one_packet_picture_reuses_the_received_payload() {
        let now = Instant::now();
        let sent = message(3, 512, false);
        let datagram = pack(&mut Packer::new(1), &sent, now).pop().unwrap();
        let mut receiver = Unpacker::new(1);
        let pictures = receiver.shard(&datagram, now);
        assert_eq!(pictures, [sent.as_slice()]);
        assert_eq!(pictures[0].as_ptr(), datagram[SHARD_HEADER..].as_ptr());
    }

    #[test]
    fn a_large_update_on_a_long_path_recovers_first_loss_before_a_round_trip() {
        let now = Instant::now();
        let long = Link {
            rtt: Duration::from_millis(120),
            ..FAST
        };
        let sent = message(2, 42_000, false);
        let mut packer = Packer::new(1);
        packer.pack(&sent, DATAGRAM, long, now);
        let shards = drain(&mut packer, now);
        let mut viewer = Unpacker::new(1);
        let received: Vec<_> = shards
            .iter()
            .skip(2)
            .flat_map(|shard| viewer.shard(shard, now))
            .collect();
        assert_eq!(received, [sent.as_slice()]);
        let protection = Protection::default();
        assert_eq!(protection.parity(37, 1200, long, 0, now), 3);
        assert_eq!(protection.parity(37, 1200, FAST, 0, now), 0);
        assert_eq!(protection.parity(37, 1200, long, 300_000, now), 0);
        assert_eq!(protection.parity(3, 1200, long, 0, now), 0);
    }

    #[test]
    fn medium_updates_only_keep_protection_after_loss_when_the_link_has_room() {
        let now = Instant::now();
        let mut protection = Protection::default();
        let long = Link {
            rtt: Duration::from_millis(120),
            pacing: 16_000_000,
            ahead: 0,
        };
        let thin = Link {
            pacing: 8_000_000,
            ..long
        };
        assert_eq!(protection.parity(10, 1200, long, 0, now), 0);
        protection.lost(0.02, now);
        let quiet = now + LOSSY_FOR;
        assert_eq!(protection.parity(10, 1200, long, 0, quiet), 1);
        assert_eq!(protection.parity(9, 1200, long, 0, quiet), 0);
        assert_eq!(protection.parity(10, 1200, thin, 0, quiet), 0);
        assert_eq!(protection.parity(10, 1200, long, 4000, quiet), 0);
        assert_eq!(protection.parity(10, 1200, FAST, 0, quiet), 0);
        assert_eq!(protection.parity(10, 1200, long, 0, quiet + RECENT_LOSS), 0);
    }

    #[test]
    fn finished_reports_split_at_the_wire_count_limit_and_wrap_the_frame_number() {
        let mut viewer = Unpacker::new(1);
        let now = Instant::now();
        for frame in 65_281..=65_536 {
            viewer.finished.push_back((frame, COMPLETE));
        }
        let first = viewer.tick(now, RTT, 2048).1.unwrap();
        assert_eq!(
            states(&first, COMPLETE),
            (65_281..=u16::MAX).collect::<Vec<_>>()
        );
        let last = viewer.tick(now, RTT, 2048).1.unwrap();
        assert_eq!(states(&last, COMPLETE), [0]);
        assert!(viewer.idle());
    }

    #[test]
    fn a_short_interior_piece_cannot_complete_a_truncated_picture() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let sent = message(3, 4200, false);
        let shards = pack(&mut packer, &sent, now);
        let mut viewer = Unpacker::new(1);
        assert!(
            viewer
                .shard(&shards[0].slice(..SHARD_HEADER + 1), now)
                .is_empty()
        );
        for shard in &shards[1..] {
            assert!(viewer.shard(shard, now).is_empty());
        }
        assert_eq!(viewer.shard(&shards[0], now), [sent.as_slice()]);
    }

    #[test]
    fn after_a_loss_parity_restores_a_lost_shard_without_a_resend() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let mut unpacker = Unpacker::new(1);
        let first = pack(&mut packer, &message(1, 4000, true), now);
        unpacker.shard(&first[0], now);
        let (_, report) = unpacker.tick(after(now, 5), RTT, ROOM);
        packer.report(&report.unwrap(), after(now, 45), RTT);
        drain(&mut packer, after(now, 45));

        let sent = message(2, 4000, false);
        let shards = pack(&mut packer, &sent, after(now, 46));
        let originals = sent.len().div_ceil(DATAGRAM - SHARD_HEADER);
        assert!(
            shards.len() > originals,
            "the frame carries parity after a loss"
        );
        for lost in 0..shards.len() {
            let mut unpacker = Unpacker::new(1);
            let handed: Vec<_> = shards
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != lost)
                .flat_map(|(_, shard)| unpacker.shard(shard, now))
                .collect();
            assert_eq!(handed, [sent.as_slice()], "lost shard {lost}");
        }
    }

    #[test]
    fn a_full_report_does_not_request_shards_received_before_the_next_tick() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let mut viewer = Unpacker::new(1);
        let one = pack(&mut packer, &message(1, 100, true), now);
        let two = pack(&mut packer, &message(2, 2000, false), now);
        viewer.shard(&one[0], now);
        viewer.shard(&two[0], now);
        let room = REPORT_HEADER + ENTRY_HEADER;
        let (_, report) = viewer.tick(now + QUIET, RTT, room);
        assert_eq!(states(&report.unwrap(), COMPLETE), [0]);

        viewer.shard(&two[1], after(now, 4));
        let (_, report) = viewer.tick(after(now, 5), RTT, room + 2);
        let report = report.unwrap();
        assert_eq!(states(&report, COMPLETE), [1]);
        assert!(states(&report, MISSING).is_empty());
        assert!(viewer.idle());
    }

    #[test]
    fn a_slow_link_does_not_request_a_packet_before_its_usual_arrival() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let mut viewer = Unpacker::new(1);
        let rtt = Duration::from_millis(8);
        let picture = message(1, 3000, true);
        let shards = pack(&mut packer, &picture, now);
        viewer.shard(&shards[0], now);
        viewer.shard(&shards[1], after(now, 19));
        assert!(viewer.tick(after(now, 35), rtt, ROOM).1.is_none());
        assert_eq!(viewer.shard(&shards[2], after(now, 38)), [picture]);
    }

    #[test]
    fn a_repair_has_time_to_cross_a_low_bandwidth_link() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let mut viewer = Unpacker::new(1);
        let rtt = Duration::from_millis(8);
        let transit = Duration::from_millis(19);
        let picture = message(1, 4000, true);
        let shards = pack(&mut packer, &picture, now);
        viewer.shard(&shards[0], now);
        viewer.shard(&shards[1], now + transit);
        let last = now + transit * 2;
        viewer.shard(&shards[2], last);
        let ask = last + REPORT_EVERY * 4;
        let (_, report) = viewer.tick(ask, rtt, ROOM);
        let report = report.unwrap();
        assert_eq!(states(&report, MISSING), [0]);
        packer.report(&report, ask + rtt / 2, rtt);
        let repair = drain(&mut packer, ask + rtt / 2);
        assert_eq!(repair, [shards[3].clone()]);
        let arrives = ask + rtt + transit;
        for tick in 1..=5 {
            let (_, report) = viewer.tick(ask + REPORT_EVERY * tick, rtt, ROOM);
            assert!(report.is_none_or(|report| states(&report, LOST).is_empty()));
        }
        assert_eq!(viewer.shard(&repair[0], arrives), [picture]);
    }

    #[test]
    fn a_slow_previous_picture_leaves_time_to_repair_the_final_picture() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let mut viewer = Unpacker::new(1);
        let rtt = Duration::from_millis(8);
        let first = pack(&mut packer, &message(1, 2000, true), now);
        viewer.shard(&first[0], now);
        viewer.shard(&first[1], after(now, 15));
        let (_, report) = viewer.tick(after(now, 20), rtt, ROOM);
        packer.report(&report.unwrap(), after(now, 24), rtt);

        let last = message(2, 2000, false);
        let sent = after(now, 1000);
        let shards = pack(&mut packer, &last, sent);
        let received = sent + rtt / 2;
        viewer.shard(&shards[0], received);
        // At a 5 ms feedback cadence, reserving only the measured packet
        // spacing would leave 3 ms for an 8 ms round trip.
        for step in 1..=7 {
            let tick = received + REPORT_EVERY * step;
            let Some(report) = viewer.tick(tick, rtt, ROOM).1 else {
                continue;
            };
            assert_eq!(states(&report, MISSING), [1]);
            assert!(tick + rtt < received + frame_wait(rtt));
            packer.report(&report, tick + rtt / 2, rtt);
            let resent = drain(&mut packer, tick + rtt / 2);
            assert_eq!(resent, [shards[1].clone()]);
            assert_eq!(viewer.shard(&resent[0], tick + rtt), [last]);
            return;
        }
        panic!("no repair request before the picture expired");
    }

    #[test]
    fn a_missing_shard_is_asked_for_when_it_first_fits() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let mut viewer = Unpacker::new(1);
        let two = pack(&mut packer, &message(1, 2000, true), now);
        viewer.shard(&two[0], now);
        let room = REPORT_HEADER + ENTRY_HEADER;
        assert!(viewer.tick(now + QUIET, RTT, room).1.is_none());
        let (_, report) = viewer.tick(after(now, 4), RTT, room + 2);
        let entries = entries(&report.unwrap());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].indices, [1]);
        assert!(viewer.tick(after(now, 5), RTT, ROOM).1.is_none());
    }

    #[test]
    fn a_new_keyframe_releases_the_bytes_of_superseded_frames_but_preserves_loss_accounting() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let sent = message(1, 120_000, false);
        packer.pack(&sent, DATAGRAM, FAST, now);
        packer.sent(now);
        packer.pack(&message(2, 32, true), DATAGRAM, FAST, now);
        assert_eq!(packer.frames[0].shards.capacity(), 0);
        assert_eq!(packer.frames[0].sent_at.capacity(), 0);
        packer.resend(0, &[0], now + RTT, RTT);
        assert!(packer.again.is_empty());
        assert_eq!(packer.end(), [1, 2]);
    }

    #[test]
    fn repeated_requests_queue_each_shard_once_in_requested_order() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let shards = pack(&mut packer, &message(1, 12_000, true), now);
        let at = now + RTT;
        packer.resend(0, &[3, 3, 1, usize::MAX], at, RTT);
        packer.resend(0, &[], at, RTT);
        packer.resend(0, &[0, 1], at, RTT);
        let mut expected = vec![shards[3].clone(), shards[1].clone()];
        expected.extend(
            shards
                .iter()
                .enumerate()
                .filter(|(i, _)| ![1, 3].contains(i))
                .map(|(_, shard)| shard.clone()),
        );
        assert_eq!(
            packer.waiting_bytes(),
            shards
                .iter()
                .map(|shard| shard.len() + PACKET_BYTES)
                .sum::<usize>()
        );
        assert_eq!(drain(&mut packer, at), expected);
        assert_eq!(packer.waiting_bytes(), 0);
        packer.resend(0, &[], at, RTT);
        assert!(packer.next(at).is_none());
        packer.resend(0, &[], at + RTT, RTT);
        assert_eq!(drain(&mut packer, at + RTT), shards);
    }

    #[test]
    fn confirmed_loss_stops_already_queued_repairs_of_dependent_pictures() {
        let now = Instant::now();
        let at = now + RTT;
        let mut packer = Packer::new(1);
        packer.next = u16::MAX - 1;
        let first = pack(&mut packer, &message(u32::MAX - 1, 4500, true), now);
        pack(&mut packer, &message(u32::MAX, 4000, false), now);
        pack(&mut packer, &message(0, 120_000, false), now);
        packer.pack(&message(1, 55_000, false), DATAGRAM, FAST, now);
        packer.resend(0, &[1], at, RTT);
        packer.resend(2, &[], at, RTT);
        let mut report = Report::new(1, ROOM);
        assert!(report.add(u64::from(u16::MAX), LOST, None));
        let loss = report.finish().unwrap();
        packer.report(&loss, at, RTT);
        packer.report(&loss, at, RTT);
        let sent = drain(&mut packer, at);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0], first[1]);
        // Report the confirmed loss and unsent update. The picture
        // already on the wire still gets its own delivery report.
        assert_eq!(packer.lost(), [u32::MAX, 1]);
        let mut arrived = Report::new(1, ROOM);
        assert!(arrived.add(0, COMPLETE, None));
        packer.report(&arrived.finish().unwrap(), at, RTT);
        assert!(packer.lost().is_empty());
        assert_eq!(packer.end(), [u32::MAX - 1]);
    }

    #[test]
    fn a_request_beside_a_loss_only_retries_pictures_outside_the_broken_chain() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let mut viewer = Unpacker::new(1);
        let key = pack(&mut packer, &message(1, 1900, true), now);
        let dependent = pack(&mut packer, &message(2, 1900, false), now);
        // Picture 3 may have arrived over a reliable transport.
        let later = pack(&mut packer, &message(4, 1900, false), now);
        viewer.shard(&key[0], now);
        let at = now + frame_wait(RTT);
        viewer.shard(&dependent[0], at);
        viewer.shard(&later[0], at);
        let (_, report) = viewer.tick(at + QUIET, RTT, ROOM);
        let report = report.unwrap();
        assert_eq!(states(&report, LOST), [0]);
        assert_eq!(states(&report, MISSING), [1, 2]);
        packer.report(&report, at + RTT, RTT);
        assert_eq!(packer.lost(), [1]);
        assert_eq!(drain(&mut packer, at + RTT), [later[1].clone()]);
        let (_, report) = viewer.tick(at + 2 * frame_wait(RTT), RTT, ROOM);
        packer.report(&report.unwrap(), at + 3 * frame_wait(RTT), RTT);
        assert_eq!(packer.lost(), [2, 4]);
    }

    #[test]
    fn cancelling_only_parity_keeps_the_original_delivery_accounting() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        pack(&mut packer, &message(1, 100, true), now);
        let link = Link {
            rtt: LEAST_WAIT,
            ..FAST
        };
        packer.pack(&message(2, 40_000, false), DATAGRAM, link, now);
        let parity = packer.frames[1].recoveries;
        assert!(parity > 0);
        for _ in 0..packer.frames[1].shards.len() - parity {
            packer.sent(now);
        }
        assert_eq!(packer.frames[1].unsent().len(), parity);

        let mut report = Report::new(1, ROOM);
        assert!(report.add(0, LOST, None));
        assert!(report.add(1, COMPLETE, None));
        packer.report(&report.finish().unwrap(), now + link.rtt, link.rtt);
        assert_eq!(packer.lost(), [1]);
        assert!(packer.frames.is_empty());
    }

    #[test]
    fn a_late_loss_does_not_discard_a_new_key_or_anchor_and_its_deltas() {
        for flag in [viewer::KEY, viewer::ANCHOR] {
            let now = Instant::now();
            let mut packer = Packer::new(1);
            pack(&mut packer, &message(1, 4500, true), now);
            pack(&mut packer, &message(2, 1400, false), now);
            let mut refresh = message(3, 6000, false);
            refresh[5] = flag;
            let shards = pack(&mut packer, &refresh, now);
            let delta = message(4, 512, false);
            packer.pack(&delta, DATAGRAM, FAST, now + RTT);
            packer.resend(2, &[2], now + RTT, RTT);
            let mut report = Report::new(1, ROOM);
            assert!(report.add(1, LOST, None));
            packer.report(&report.finish().unwrap(), now + RTT, RTT);
            let sent = drain(&mut packer, now + RTT);
            assert_eq!(sent.len(), 2);
            assert_eq!(sent[0], shards[2]);
            assert_eq!(&sent[1][SHARD_HEADER..], delta);
            assert_eq!(packer.lost(), [2]);
        }
    }

    #[test]
    fn settling_one_frame_keeps_the_next_frames_retries() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let first = pack(&mut packer, &message(1, 5000, true), now);
        let second = pack(&mut packer, &message(2, 4000, false), now);
        let at = now + RTT;
        packer.resend(0, &[], at, RTT);
        packer.resend(1, &[1], at, RTT);
        assert_eq!(packer.next(at), Some(first[0].clone()));
        packer.sent(at);
        packer.settle(0);
        assert_eq!(drain(&mut packer, at), [second[1].clone()]);
        assert_eq!(packer.end(), [2]);
    }

    #[test]
    fn retrying_the_first_shard_does_not_extend_the_viewer_deadline() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        pack(&mut packer, &message(1, 4000, true), now);
        for attempt in 1..40 {
            let at = after(now, attempt * 100);
            packer.resend(0, &[0], at, RTT);
            assert_eq!(drain(&mut packer, at).len(), 1);
        }
        let last = now + LONGEST_FRAME - RTT;
        packer.resend(0, &[0], last, RTT);
        assert!(packer.next(last).is_some());
        assert!(packer.next(last + RTT / 2).is_none());
        packer.resend(0, &[0], now + LONGEST_FRAME, RTT);
        assert!(packer.next(now + LONGEST_FRAME).is_none());
    }

    #[test]
    fn a_late_request_cannot_send_a_forgotten_frame() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        pack(&mut packer, &message(1, 4000, true), now);
        let expiry = packer.frames[0].forget_at();
        packer.resend(0, &[], expiry - RTT / 2, RTT);
        assert!(packer.next(expiry).is_none());
        assert_eq!(packer.lost(), [1]);
        assert!(packer.again.is_empty());
    }

    #[test]
    fn retries_stop_when_the_remaining_originals_expire() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        packer.pack(&message(1, 4000, true), DATAGRAM, FAST, now);
        packer.sent(now);
        let deadline = packer.frames[0].deadline;
        packer.resend(0, &[], deadline - RTT / 2, RTT);
        assert!(packer.next(deadline).is_none());
        assert_eq!(packer.lost(), [1]);
        assert!(packer.end().is_empty());
    }

    #[test]
    fn a_missing_shard_comes_again_while_its_frame_has_time() {
        let now = Instant::now();
        let mut packer = Packer::new(2);
        let mut unpacker = Unpacker::new(2);
        let sent = message(1, 3000, true);
        let shards = pack(&mut packer, &sent, now);
        for shard in shards.iter().skip(1) {
            assert_eq!(unpacker.shard(shard, now), Vec::<Bytes>::new());
        }
        let (handed, report) = unpacker.tick(now + QUIET, RTT, ROOM);
        assert_eq!(handed, Vec::<Bytes>::new());
        packer.report(&report.unwrap(), now + RTT, RTT);
        let again = drain(&mut packer, now + RTT);
        assert_eq!(again, vec![shards[0].clone()]);
        assert_eq!(
            unpacker.shard(&again[0], now + RTT),
            vec![Bytes::from(sent)]
        );
    }

    #[test]
    fn a_frame_that_stops_coming_is_given_up_and_a_keyframe_passes_it() {
        let now = Instant::now();
        let mut packer = Packer::new(3);
        let mut unpacker = Unpacker::new(3);
        let stuck = pack(&mut packer, &message(1, 3000, true), now);
        unpacker.shard(&stuck[1], now);
        let delta = pack(&mut packer, &message(2, 100, false), now);
        assert!(
            unpacker.shard(&delta[0], now).is_empty(),
            "a delta waits for the frame before it"
        );
        let key = message(3, 100, true);
        let starts = pack(&mut packer, &key, now);
        assert_eq!(unpacker.shard(&starts[0], now), vec![Bytes::from(key)]);

        let late = pack(&mut packer, &message(4, 3000, false), now);
        unpacker.shard(&late[0], now);
        let after = message(5, 100, false);
        let next = pack(&mut packer, &after, now);
        unpacker.shard(&next[0], now);
        let (handed, report) = unpacker.tick(now + frame_wait(RTT) * 2, RTT, ROOM);
        assert_eq!(handed, vec![Bytes::from(after)]);
        assert_ne!(states(&report.unwrap(), LOST), Vec::<u16>::new());
    }

    #[test]
    fn a_stream_that_starts_over_hands_on_what_was_whole_and_gives_up_the_rest() {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        let mut unpacker = Unpacker::new(1);
        let stuck = pack(&mut packer, &message(1, 3000, false), now);
        unpacker.shard(&stuck[0], now);
        let whole = message(2, 100, false);
        let shards = pack(&mut packer, &whole, now);
        assert_eq!(unpacker.shard(&shards[0], now), Vec::<Bytes>::new());
        for id in 3..600 {
            pack(&mut packer, &message(id, 100, false), now);
        }
        let later = message(600, 100, true);
        let starts = pack(&mut packer, &later, now);
        assert_eq!(
            unpacker.shard(&starts[0], now),
            vec![Bytes::from(whole), Bytes::from(later)]
        );
        let (_, report) = unpacker.tick(now, RTT, ROOM);
        assert_eq!(states(&report.unwrap(), LOST), [0]);
    }

    fn crafted(frame: u16, originals: u16, recoveries: u16, length: u32, body: usize) -> Bytes {
        let mut datagram = vec![SHARD];
        datagram.extend(1u16.to_be_bytes());
        datagram.extend(frame.to_be_bytes());
        datagram.extend(0u16.to_be_bytes());
        datagram.extend(originals.to_be_bytes());
        datagram.extend(recoveries.to_be_bytes());
        datagram.extend(length.to_be_bytes());
        datagram.extend(std::iter::repeat_n(0u8, body));
        datagram.into()
    }

    #[test]
    fn a_crafted_shard_neither_ends_the_viewer_nor_takes_its_memory() {
        let now = Instant::now();
        let mut unpacker = Unpacker::new(1);
        let overflowing = crafted(0, 40_000, 40_000, 100, 100);
        assert_eq!(unpacker.shard(&overflowing, now), Vec::<Bytes>::new());
        for (frame, originals, recoveries, length, body) in [
            (1, 32_767, 32_767, 100, 2),
            (2, 2, 0, 100, 100),
            (3, 1, 0, u32::MAX, 2),
        ] {
            unpacker.shard(&crafted(frame, originals, recoveries, length, body), now);
        }
        assert_eq!(unpacker.held, 0);
        for frame in 10..500 {
            unpacker.shard(&crafted(frame, 16_000, 16_000, 8_000_000, 500), now);
        }
        assert!(
            unpacker.held > 0 && unpacker.held <= MOST_HELD,
            "{}",
            unpacker.held
        );
        assert!(unpacker.frames.len() < 40);
    }
}
