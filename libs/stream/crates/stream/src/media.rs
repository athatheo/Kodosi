use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use bytes::{BufMut, Bytes, BytesMut};

use crate::viewer;

pub const SHARD: u8 = 0x01;
pub const REPORT: u8 = 0x02;
const SHARD_HEADER: usize = 1 + 2 + 2 + 2 + 2 + 2 + 4;
const REPORT_HEADER: usize = 1 + 2 + 1;
const ENTRY_HEADER: usize = 2 + 1 + 2;
const COMPLETE: u8 = 0;
const LOST: u8 = 1;
const MISSING: u8 = 2;
const REPORT_MARGIN: Duration = Duration::from_millis(250);
const LOSSY_FOR: Duration = Duration::from_millis(400);
const LEAST_PARITY: f64 = 0.1;
const MOST_PARITY: f64 = 0.5;
const LEAST_WAIT: Duration = Duration::from_millis(33);
const WAIT_MARGIN: Duration = Duration::from_millis(10);
const LONGEST_FRAME: Duration = Duration::from_secs(4);
const QUIET: Duration = Duration::from_millis(3);
const QUIET_GAPS: u32 = 2;
const MOST_SHARDS: usize = 32_768;
const MOST_FRAME_BYTES: usize = 8 * 1024 * 1024;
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
    sent: usize,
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
    fn forget_at(&self) -> Instant {
        self.deadline
            .max(self.last_sent_at.unwrap_or(self.deadline))
            + self.answer
    }

    fn worth_sending(&self, now: Instant, rtt: Duration) -> bool {
        self.sent_at
            .first()
            .is_some_and(|first| now + rtt / 2 < *first + LONGEST_FRAME)
    }

    fn unsent(&self) -> &[Bytes] {
        if self.rest == Rest::Waits {
            &self.shards[self.sent..]
        } else {
            &[]
        }
    }
}

struct Again {
    frame: u16,
    index: usize,
    asked_at: Instant,
    until: Instant,
    shard: Bytes,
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
                earlier.rest = Rest::Passed;
            }
            self.again.clear();
        }
        let frame = self.next;
        self.next = self.next.wrapping_add(1);
        let room = datagram_bytes.saturating_sub(SHARD_HEADER) & !1;
        let originals = message.len().div_ceil(room.max(2)).clamp(1, MOST_SHARDS);
        let ahead = self.waiting_bytes().saturating_add(link.ahead);
        let parity = self
            .protection
            .parity(originals, link, ahead, now)
            .min(MOST_SHARDS - originals);
        let shard_bytes = part_bytes(message.len(), originals);
        // Only parity needs fixed-width input. Borrow the originals until the final
        // datagrams are built and pad only the short tail for Reed-Solomon.
        let piece = |index: usize| {
            let start = (index * shard_bytes).min(message.len());
            &message[start..(start + shard_bytes).min(message.len())]
        };
        let recoveries = if parity > 0 {
            let pieces = (0..originals).map(|index| {
                let bytes = piece(index);
                if bytes.len() == shard_bytes {
                    std::borrow::Cow::Borrowed(bytes)
                } else {
                    let mut padded = vec![0; shard_bytes];
                    padded[..bytes.len()].copy_from_slice(bytes);
                    std::borrow::Cow::Owned(padded)
                }
            });
            reed_solomon_simd::encode(originals, parity, pieces).unwrap_or_default()
        } else {
            Vec::new()
        };
        let count = |shards: usize| u16::try_from(shards).unwrap_or(u16::MAX);
        let header = Header {
            flow: self.flow,
            frame,
            index: 0,
            originals: count(originals),
            recoveries: count(recoveries.len()),
            length: u32::try_from(message.len()).unwrap_or(u32::MAX),
        };
        let shards: Vec<Bytes> = (0..originals)
            .map(piece)
            .chain(recoveries.iter().map(Vec::as_slice))
            .enumerate()
            .map(|(index, piece)| {
                Header {
                    index: count(index),
                    ..header
                }
                .shard(
                    piece,
                    if recoveries.is_empty() {
                        piece.len()
                    } else {
                        shard_bytes
                    },
                )
            })
            .collect();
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
            sent: 0,
            sent_at: Vec::new(),
            last_sent_at: None,
            recoveries: recoveries.len(),
            rest: Rest::Waits,
            told: false,
        });
    }

    pub fn next(&mut self, now: Instant) -> Option<Bytes> {
        self.expire(now);
        if let Some(again) = self.again.front() {
            return Some(again.shard.clone());
        }
        self.frames
            .iter()
            .find_map(|packed| packed.unsent().first().cloned())
    }

    pub fn sent(&mut self, now: Instant) {
        if let Some(again) = self.again.pop_front() {
            if let Some(packed) = self
                .frames
                .iter_mut()
                .find(|packed| packed.frame == again.frame)
            {
                packed.sent_at[again.index] = now;
                packed.last_sent_at = Some(now);
            }
            return;
        }
        if let Some(packed) = self
            .frames
            .iter_mut()
            .find(|packed| !packed.unsent().is_empty())
        {
            packed.sent += 1;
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
                LOST => {
                    let packed = &mut self.frames[position];
                    if packed.rest == Rest::Waits {
                        self.protection.lost(1.0, now);
                    }
                    if !std::mem::replace(&mut packed.told, true) {
                        self.lost.extend(packed.id);
                    }
                    self.settle(position);
                }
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
        let missing: Vec<usize> = if indices.is_empty() {
            (0..packed.sent).filter(gone).collect()
        } else {
            indices.iter().copied().filter(gone).collect()
        };
        if missing.is_empty() {
            return;
        }
        let fraction = missing.len() as f64 / packed.shards.len() as f64;
        self.protection.lost(fraction, now);
        if packed.told || !packed.worth_sending(now, rtt) {
            return;
        }
        for index in missing {
            let waits = self
                .again
                .iter()
                .any(|again| again.frame == packed.frame && again.index == index);
            if !waits {
                self.again.push_back(Again {
                    frame: packed.frame,
                    index,
                    asked_at: now,
                    until: now + rtt,
                    shard: packed.shards[index].clone(),
                });
            }
        }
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
            packed.rest = Rest::Dropped;
            let dropped = packed.shards.len() - packed.sent;
            if dropped > packed.recoveries && !std::mem::replace(&mut packed.told, true) {
                self.lost.extend(packed.id);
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
        let again = self.again.iter().map(|again| &again.shard);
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
    fn parity(&self, originals: usize, link: Link, ahead: usize, now: Instant) -> usize {
        if self.lossy_until.is_none_or(|until| now >= until) {
            // On a long path, losing one piece stalls all dependent pictures for
            // several refreshes. Spend up to 10% of a large frame on repair only
            // while the send queue is short. Keep small updates and LAN traffic lean.
            if originals >= 20
                && link.rtt >= LEAST_WAIT
                && link.pacing > 0
                && crossing(ahead, link.pacing) < LEAST_WAIT / 2
            {
                return originals / 10;
            }
            return 0;
        }
        let ratio = (2.0 * self.loss).clamp(LEAST_PARITY, MOST_PARITY);
        let parity = (originals as f64 * ratio).ceil() as usize;
        parity.clamp(1, MOST_SHARDS)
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
    told: Vec<(u64, u8, Vec<u16>)>,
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
        let originals = &self.shards[..self.originals];
        if originals.iter().all(Option::is_some) {
            return Some(self.joined(originals.iter().flatten().map(AsRef::as_ref)));
        }
        if self.recoveries == 0 {
            return None;
        }
        let present = |range: std::ops::Range<usize>| {
            self.shards[range]
                .iter()
                .enumerate()
                .filter_map(|(index, shard)| shard.as_ref().map(|shard| (index, shard.as_ref())))
                .collect::<Vec<_>>()
        };
        let restored = reed_solomon_simd::decode(
            self.originals,
            self.recoveries,
            present(0..self.originals),
            present(self.originals..self.shards.len()),
        )
        .ok()?;
        let pieces = (0..self.originals).map(|index| {
            self.shards[index]
                .as_deref()
                .or_else(|| restored.get(&index).map(Vec::as_slice))
        });
        let pieces: Option<Vec<&[u8]>> = pieces.collect();
        Some(self.joined(pieces?.into_iter()))
    }

    fn joined<'a>(&self, pieces: impl Iterator<Item = &'a [u8]>) -> Bytes {
        let mut whole = BytesMut::with_capacity(self.length);
        for piece in pieces {
            whole.put_slice(piece);
        }
        whole.truncate(self.length);
        whole.freeze()
    }

    fn missing(&self) -> Vec<u16> {
        self.shards[..self.originals]
            .iter()
            .enumerate()
            .filter(|(_, shard)| shard.is_none())
            .map(|(index, _)| u16::try_from(index).unwrap_or(u16::MAX))
            .take(MOST_LISTED)
            .collect()
    }

    fn quiet(&self, spacing: Duration) -> Duration {
        (self.widest.max(spacing) * QUIET_GAPS).max(QUIET)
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
            told: Vec::new(),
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
                    None => self.told.push((earlier, LOST, Vec::new())),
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
            self.told.push((frame, COMPLETE, Vec::new()));
            if assembly.arrived > 1 {
                self.spacing = assembly.widest.max(self.spacing * 7 / 8);
            }
            handed.extend(self.hand_on(now, None));
        }
        handed
    }

    pub fn idle(&self) -> bool {
        self.frames.is_empty() && self.told.is_empty()
    }

    pub fn tick(
        &mut self,
        now: Instant,
        rtt: Duration,
        room: usize,
    ) -> (Vec<Bytes>, Option<Bytes>) {
        self.rtt = rtt;
        let handed = self.hand_on(now, Some(rtt));
        let newest = self.frames.keys().next_back().copied();
        for (&frame, assembly) in &mut self.frames {
            if assembly.whole.is_some() {
                continue;
            }
            let quiet = assembly.quiet(self.spacing);
            let later = newest.is_some_and(|newest| newest > frame);
            let still = now.saturating_duration_since(assembly.last_at) >= quiet;
            let asked = assembly
                .asked_at
                .is_some_and(|at| now.saturating_duration_since(at) < (rtt / 2).max(quiet));
            if (later || still) && !asked {
                assembly.asked_at = Some(now);
                self.told
                    .retain(|(told, state, _)| *told != frame || *state != MISSING);
                self.told.push((frame, MISSING, assembly.missing()));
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
                if !self.frames.contains_key(&absent) && !asked {
                    self.asked_absent.insert(absent, now);
                    self.told.push((absent, MISSING, Vec::new()));
                }
            }
        }
        (handed, self.report(room))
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
                        since(assembly.last_at) > frame_wait(rtt)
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
                        self.told.push((skipped, LOST, Vec::new()));
                    }
                }
                self.next = Some(starts);
            } else if late {
                self.remove(next);
                self.told.push((next, LOST, Vec::new()));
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

    fn report(&mut self, room: usize) -> Option<Bytes> {
        if self.told.is_empty() {
            return None;
        }
        let mut report = BytesMut::with_capacity(room);
        report.put_u8(REPORT);
        report.put_u16(self.flow);
        report.put_u8(0);
        let mut count: u8 = 0;
        let mut taken = 0;
        for (frame, state, indices) in &self.told {
            if count == u8::MAX || report.len() + ENTRY_HEADER > room {
                break;
            }
            let fit = (room - report.len() - ENTRY_HEADER) / 2;
            if *state == MISSING && !indices.is_empty() && fit == 0 {
                break;
            }
            let indices = &indices[..indices.len().min(fit)];
            report.put_u16(*frame as u16);
            report.put_u8(*state);
            report.put_u16(u16::try_from(indices.len()).unwrap_or(u16::MAX));
            for index in indices {
                report.put_u16(*index);
            }
            count += 1;
            taken += 1;
        }
        self.told.drain(..taken);
        report[REPORT_HEADER - 1] = count;
        Some(report.freeze())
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
        assert_eq!(protection.parity(37, long, 0, now), 3);
        assert_eq!(protection.parity(37, FAST, 0, now), 0);
        assert_eq!(protection.parity(37, long, 300_000, now), 0);
        assert_eq!(protection.parity(3, long, 0, now), 0);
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
