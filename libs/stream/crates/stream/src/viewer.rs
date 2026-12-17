use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use bytes::{BufMut, Bytes, BytesMut};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{Codec, FrameKind, Region, detail};

pub const JSON: u8 = 0;
pub const FRAME: u8 = 1;
pub const UNCHANGED: u8 = 2;
pub const SOUND: u8 = 3;
const FRAME_HEADER: usize = 1 + 4 + 1 + 1;
pub(crate) const KEY: u8 = 1;
pub(crate) const ANCHOR: u8 = 2;
const REGION: u8 = 4;
const DETAIL: u8 = 8;
const REGION_BYTES: usize = 4 * 4;

// State can overtake unread pictures. A lock screen or tab switch
// must discard those pictures and free the slots for the next source.
#[derive(Default)]
pub struct Pictures(Mutex<Queue>);

#[derive(Default, PartialEq)]
enum Detail {
    #[default]
    Current,
    Missed,
    Retried,
}

#[derive(Default)]
struct Queue {
    video: VecDeque<Bytes>,
    tiles: VecDeque<detail::Update>,
    detail: Detail,
    flight: VecDeque<SentTile>,
    shortest: Option<(Instant, Duration)>,
    credit: usize,
    slots: usize,
}

struct SentTile {
    receipt: [u32; 2],
    bytes: usize,
    at: Instant,
}

impl Queue {
    fn received(&mut self, receipt: [u32; 2], bitrate: u32, now: Instant) -> bool {
        let Some(index) = self.flight.iter().position(|tile| tile.receipt == receipt) else {
            return false;
        };
        let Some(sent) = self.flight.remove(index) else {
            return false;
        };
        let elapsed = now.saturating_duration_since(sent.at);
        let (since, round) = self
            .shortest
            .filter(|(at, _)| now.saturating_duration_since(*at) < crate::flow::ROUND_WINDOW)
            .unwrap_or((now, elapsed));
        let round = round.min(elapsed);
        self.shortest = Some((since, round));
        let allowance = u128::from(bitrate) * round.as_micros() / 8_000_000;
        self.credit = allowance.min(64 * 1024) as usize;
        self.slots = if bitrate == 0 || elapsed > round + Duration::from_millis(25) {
            (self.slots / 2).max(1)
        } else {
            (self.slots.max(1) + 1).min(8)
        };
        !self.tiles.is_empty()
    }

    fn take(&mut self, now: Instant) -> Option<Bytes> {
        if let Some(frame) = self.video.pop_front() {
            return Some(frame);
        }
        let next = self.tiles.front()?;
        if self
            .flight
            .front()
            .is_some_and(|sent| now.saturating_duration_since(sent.at) >= Duration::from_secs(2))
        {
            self.flight.clear();
            self.shortest = None;
            self.slots = 1;
        }
        if !self.flight.is_empty()
            && (self.flight.len() >= self.slots
                || self.flight.iter().map(|t| t.bytes).sum::<usize>() + next.bytes().len()
                    > self.credit)
        {
            return None;
        }
        let tile = self.tiles.pop_front()?;
        self.flight.push_back(SentTile {
            receipt: tile.receipt()?,
            bytes: tile.bytes().len(),
            at: now,
        });
        Some(tile.bytes().clone())
    }
}

impl Pictures {
    pub fn retire(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Queue::default();
    }

    pub fn queued(&self) -> usize {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .video
            .len()
    }

    pub(crate) fn needs_detail(&self, now: Instant) -> bool {
        let queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        queue.detail == Detail::Missed
            && queue.video.is_empty()
            && queue.tiles.is_empty()
            && queue
                .flight
                .back()
                .is_none_or(|last| now.saturating_duration_since(last.at) >= Duration::from_secs(2))
    }

    pub fn push(&self, message: Bytes) -> bool {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if message.first() == Some(&detail::MESSAGE) {
            if queue.tiles.len() >= detail::MAX_TILES
                || queue.tiles.iter().map(|p| p.bytes().len()).sum::<usize>() + message.len()
                    > detail::MAX_REFRESH
            {
                if queue.detail == Detail::Current {
                    queue.detail = Detail::Missed;
                }
                return false;
            }
            let Some(tile) = detail::Update::decode(message).filter(detail::Update::is_tile) else {
                return false;
            };
            if tile.bytes().len() <= 2048
                && let Some(index) = queue.tiles.iter().position(|old| old.bytes().len() > 2048)
            {
                queue.tiles.insert(index, tile);
            } else {
                queue.tiles.push_back(tile);
            }
            return true;
        }
        if queue.video.len() >= crate::flow::QUEUED_MOST {
            return false;
        }
        if (!queue.tiles.is_empty() || queue.detail != Detail::Current)
            && message.first() == Some(&FRAME)
        {
            let frame = Frame::decode(&message);
            // One repair per still picture. An observer that cannot keep up with
            // a full refresh must not force every viewer to receive it forever.
            if frame.as_ref().is_some_and(|f| f.kind != FrameKind::Delta) {
                if queue.detail == Detail::Missed {
                    queue.detail = Detail::Retried;
                }
            } else if frame
                .as_ref()
                .and_then(|f| f.detail.as_ref())
                .is_some_and(|update| {
                    update.is_reset() || queue.detail == Detail::Retried && update.changes_pixels()
                })
            {
                queue.detail = Detail::Current;
            }
            let changes = frame.and_then(|f| f.detail);
            queue
                .tiles
                .retain(|tile| changes.as_ref().is_some_and(|update| update.keeps(tile)));
        }
        queue.video.push_back(message);
        true
    }

    pub fn received(&self, tile: [u32; 2], bitrate: u32, now: Instant) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .received(tile, bitrate, now)
    }

    pub fn take(&self) -> Option<Bytes> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(Instant::now())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Viewer {
    pub id: String,
    pub person: String,
    pub name: String,
    pub local: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub id: u32,
    pub codec: Codec,
    pub kind: FrameKind,
    pub region: Option<Region>,
    pub detail: Option<detail::Update>,
    pub data: Bytes,
}

impl Frame {
    pub fn encode(&self) -> Bytes {
        let extra = self
            .detail
            .as_ref()
            .map_or(0, |update| 4 + update.bytes().len());
        let mut message =
            BytesMut::with_capacity(FRAME_HEADER + REGION_BYTES + extra + self.data.len());
        message.put_u8(FRAME);
        message.put_u32(self.id);
        let mut flags = match self.kind {
            FrameKind::Delta => 0,
            FrameKind::Key => KEY,
            FrameKind::Anchor => ANCHOR,
        };
        if self.region.is_some() {
            flags |= REGION;
        }
        if self.detail.is_some() {
            flags |= DETAIL;
        }
        message.put_u8(flags);
        message.put_u8(self.codec.wire());
        if let Some(region) = self.region {
            for value in [region.x, region.y, region.width, region.height] {
                message.put_f32(value as f32);
            }
        }
        if let Some(update) = &self.detail {
            update.write(&mut message);
        }
        message.put_slice(&self.data);
        message.freeze()
    }

    pub fn decode(message: &Bytes) -> Option<Self> {
        let header = message.get(..FRAME_HEADER)?;
        if header[0] != FRAME {
            return None;
        }
        let id = u32::from_be_bytes([header[1], header[2], header[3], header[4]]);
        let flags = header[5];
        let codec = Codec::from_wire(header[6])?;
        let kind = if flags & KEY != 0 {
            FrameKind::Key
        } else if flags & ANCHOR != 0 {
            FrameKind::Anchor
        } else {
            FrameKind::Delta
        };
        let (region, start) = if flags & REGION == 0 {
            (None, FRAME_HEADER)
        } else {
            let values = message.get(FRAME_HEADER..FRAME_HEADER + REGION_BYTES)?;
            let value = |index: usize| {
                let at = index * 4;
                f64::from(f32::from_be_bytes([
                    values[at],
                    values[at + 1],
                    values[at + 2],
                    values[at + 3],
                ]))
            };
            let region = Region {
                x: value(0),
                y: value(1),
                width: value(2),
                height: value(3),
            };
            (Some(region), FRAME_HEADER + REGION_BYTES)
        };
        let mut data = message.slice(start..);
        let detail = if flags & DETAIL != 0 {
            Some(detail::Update::read(&mut data).filter(|update| !update.is_tile())?)
        } else {
            None
        };
        (!data.is_empty()).then_some(Self {
            id,
            codec,
            kind,
            region,
            detail,
            data,
        })
    }
}

pub const fn unchanged() -> Bytes {
    Bytes::from_static(&[UNCHANGED])
}

pub fn json(value: &impl Serialize) -> Bytes {
    let mut message = vec![JSON];
    if serde_json::to_writer(&mut message, value).is_err() {
        message.truncate(1);
    }
    message.into()
}

pub fn from_json<T: DeserializeOwned>(message: &[u8]) -> Option<T> {
    match message.split_first() {
        Some((&JSON, body)) => serde_json::from_slice(body).ok(),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Input {
    Mouse {
        action: MouseAction,
        x: f64,
        y: f64,
        #[serde(default)]
        button: MouseButton,
        #[serde(default)]
        clicks: u8,
        #[serde(default)]
        delta_x: f64,
        #[serde(default)]
        delta_y: f64,
        #[serde(default)]
        modifiers: u8,
    },
    Key {
        action: KeyAction,
        key: String,
        code: String,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        key_code: u32,
        #[serde(default)]
        modifiers: u8,
    },
    Text {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseAction {
    Press,
    Release,
    Move,
    Wheel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseButton {
    #[default]
    None,
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyAction {
    Down,
    Up,
}

impl Input {
    pub fn takes_control(&self) -> bool {
        !matches!(
            self,
            Self::Mouse {
                action: MouseAction::Move | MouseAction::Release,
                ..
            } | Self::Key {
                action: KeyAction::Up,
                ..
            }
        )
    }

    pub const fn releases(&self) -> bool {
        matches!(
            self,
            Self::Mouse {
                action: MouseAction::Release,
                ..
            } | Self::Key {
                action: KeyAction::Up,
                ..
            }
        )
    }

    pub fn hover(&self) -> bool {
        matches!(
            self,
            Self::Mouse {
                action: MouseAction::Move,
                button: MouseButton::None,
                modifiers: 0,
                ..
            }
        )
    }
}

#[derive(Default)]
pub struct Pressed {
    button: MouseButton,
    clicks: u8,
    at: (f64, f64),
    keys: Vec<(String, String, u32)>,
}

impl Pressed {
    pub fn idle(&self) -> bool {
        !self.dragging() && self.keys.is_empty()
    }

    pub fn dragging(&self) -> bool {
        self.button != MouseButton::None
    }

    pub fn held_keys(&self) -> usize {
        self.keys.len()
    }

    // Reject unmatched releases even if the device has regained control since
    // the press (for example, after a source change).
    pub fn accept(&mut self, input: &Input) -> bool {
        const MOST_HELD_KEYS: usize = 256;
        match input {
            Input::Mouse {
                action,
                x,
                y,
                button,
                clicks,
                ..
            } => {
                match action {
                    MouseAction::Press if *button == MouseButton::None || self.dragging() => {
                        return false;
                    }
                    MouseAction::Press => (self.button, self.clicks) = (*button, *clicks),
                    MouseAction::Release
                        if *button != self.button || self.button == MouseButton::None =>
                    {
                        return false;
                    }
                    MouseAction::Release => self.button = MouseButton::None,
                    MouseAction::Move if *button != MouseButton::None && *button != self.button => {
                        return false;
                    }
                    MouseAction::Move | MouseAction::Wheel => {}
                }
                self.at = (*x, *y);
            }
            Input::Key {
                action,
                key,
                code,
                key_code,
                ..
            } => {
                if let Some(index) = self.keys.iter().position(|(_, held, _)| held == code) {
                    self.keys.remove(index);
                } else if *action == KeyAction::Up || self.keys.len() == MOST_HELD_KEYS {
                    return false;
                }
                if *action == KeyAction::Down {
                    self.keys.push((key.clone(), code.clone(), *key_code));
                }
            }
            Input::Text { .. } => {}
        }
        true
    }

    pub fn released(self) -> impl Iterator<Item = Input> {
        let (x, y) = self.at;
        let button = (self.button != MouseButton::None).then_some(Input::Mouse {
            action: MouseAction::Release,
            x,
            y,
            button: self.button,
            clicks: self.clicks,
            delta_x: 0.0,
            delta_y: 0.0,
            modifiers: 0,
        });
        let keys = self
            .keys
            .into_iter()
            .rev()
            .map(|(key, code, key_code)| Input::Key {
                action: KeyAction::Up,
                key,
                code,
                text: None,
                key_code,
                modifiers: 0,
            });
        button.into_iter().chain(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(stamp: u32, x: u16) -> detail::Update {
        let png = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 47,
            178, 23, 0, 3, 230, 1, 209, 114, 115, 96, 200, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        detail::Update::tile(stamp, [2048, 1], [x, 0, 1, 1], &png).unwrap()
    }

    #[test]
    fn a_full_detail_queue_recovers_only_after_the_viewer_catches_up() {
        let mut flow = crate::Flow::new();
        let start = Instant::now();
        flow.seat("phone", false, false, start);
        flow.frame(1, FrameKind::Key, None, 500, start, |_| 0);
        flow.ack("phone", 1, start);
        let pictures = Pictures::default();
        let size = [2048, 1];
        let repair = Some(crate::Ask::Keyframe);
        for (id, kind, update, expected) in [
            (1, FrameKind::Key, detail::Update::reset(1, size), repair),
            (2, FrameKind::Key, detail::Update::reset(2, size), None),
            (3, FrameKind::Anchor, detail::Update::reset(3, size), None),
            (
                4,
                FrameKind::Delta,
                detail::Update::clear(4, size, &[]),
                None,
            ),
            (5, FrameKind::Delta, detail::Update::reset(5, size), repair),
        ] {
            let frame = Frame {
                id,
                codec: Codec::H264,
                kind,
                region: None,
                detail: Some(update),
                data: Bytes::from_static(b"frame"),
            };
            assert!(pictures.push(frame.encode()));
            pictures.take().unwrap();
            for x in 0..=detail::MAX_TILES {
                let tile = pixel(id, u16::try_from(x).unwrap());
                assert_eq!(pictures.push(tile.bytes().clone()), x < detail::MAX_TILES);
            }
            let now = start + Duration::from_secs(3 * u64::from(id));
            assert_eq!(flow.ask_viewers(now, |_| Some(&pictures)), None);
            while let Some(message) = pictures.take() {
                let packet = detail::Update::decode(message).unwrap();
                pictures.received(packet.receipt().unwrap(), 8_000_000, now);
            }
            assert_eq!(
                flow.ask_viewers(now, |_| Some(&pictures)),
                expected,
                "frame {id}"
            );
            assert_eq!(flow.ask_viewers(now, |_| Some(&pictures)), None);
        }
    }

    #[test]
    fn a_delta_reset_supersedes_missed_tiles_but_a_partial_clear_does_not() {
        let pictures = Pictures::default();
        for x in 0..=detail::MAX_TILES {
            pictures.push(pixel(1, u16::try_from(x).unwrap()).bytes().clone());
        }
        let delta = |id, update| {
            Frame {
                id,
                codec: Codec::H264,
                kind: FrameKind::Delta,
                region: None,
                detail: Some(update),
                data: Bytes::from_static(b"frame"),
            }
            .encode()
        };
        let size = [2048, 1];
        pictures.push(delta(2, detail::Update::clear(2, size, &[[0, 0, 1024, 1]])));
        pictures.take().unwrap();
        assert!(pictures.needs_detail(Instant::now()));
        pictures.push(delta(3, detail::Update::reset(3, size)));
        pictures.take().unwrap();
        assert!(!pictures.needs_detail(Instant::now()));
    }

    #[test]
    fn tile_receipts_open_a_bounded_window_and_stalls_do_not_block_new_video() {
        let mut queue = Queue::default();
        let tiles = [0, 1, 2, 3, 4].map(|x| pixel(12, x));
        queue.tiles.extend(tiles.iter().cloned());
        let start = Instant::now();
        let round = Duration::from_millis(60);
        assert_eq!(queue.take(start).as_ref(), Some(tiles[0].bytes()));
        assert!(queue.take(start).is_none());
        assert!(queue.received(tiles[0].receipt().unwrap(), 8_000_000, start + round));
        for tile in &tiles[1..3] {
            assert_eq!(queue.take(start + round).as_ref(), Some(tile.bytes()));
        }
        assert!(queue.take(start + round).is_none());
        assert!(!queue.received(tiles[0].receipt().unwrap(), 8_000_000, start + round));
        assert!(queue.received(tiles[2].receipt().unwrap(), 0, start + 2 * round));
        assert!(queue.take(start + 2 * round).is_none());
        queue.video.push_back(unchanged());
        assert_eq!(queue.take(start + 2 * round), Some(unchanged()));
        let later = start + Duration::from_secs(3);
        assert_eq!(queue.take(later).as_ref(), Some(tiles[3].bytes()));
        assert!(queue.take(later).is_none());
        assert!(!queue.received(tiles[1].receipt().unwrap(), 8_000_000, later));
    }

    #[test]
    fn a_second_press_cannot_overwrite_the_outstanding_button() {
        let mouse = |action, button| Input::Mouse {
            action,
            x: 10.,
            y: 20.,
            button,
            clicks: 1,
            delta_x: 0.,
            delta_y: 0.,
            modifiers: 0,
        };
        let mut pressed = Pressed::default();
        assert!(!pressed.accept(&mouse(MouseAction::Press, MouseButton::None)));
        assert!(pressed.accept(&mouse(MouseAction::Press, MouseButton::Left)));
        assert!(!pressed.accept(&mouse(MouseAction::Press, MouseButton::Right)));
        assert!(!pressed.accept(&mouse(MouseAction::Release, MouseButton::Right)));
        assert_eq!(
            pressed.released().collect::<Vec<_>>(),
            [mouse(MouseAction::Release, MouseButton::Left)]
        );
    }

    #[test]
    fn disconnect_releases_each_still_held_key_once_after_repeats_and_partial_chords() {
        let keys = [
            ("Shift", "ShiftLeft", 16),
            ("Shift", "ShiftRight", 16),
            ("a", "KeyA", 65),
        ];
        for lifted in 0..1 << keys.len() {
            let mut pressed = Pressed::default();
            let mut expected = Vec::new();
            for (index, (key, code, key_code)) in keys.iter().enumerate() {
                let event = |action| Input::Key {
                    action,
                    key: key.to_string(),
                    code: code.to_string(),
                    key_code: *key_code,
                    text: None,
                    modifiers: 0,
                };
                pressed.accept(&event(KeyAction::Down));
                pressed.accept(&event(KeyAction::Down));
                if lifted & (1 << index) != 0 {
                    pressed.accept(&event(KeyAction::Up));
                } else {
                    expected.push(event(KeyAction::Up));
                }
            }
            expected.reverse();
            assert_eq!(pressed.released().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn a_frame_has_the_header_that_viewers_read() {
        for (kind, codec, flags, byte) in [
            (FrameKind::Key, Codec::H264, 1, 0),
            (FrameKind::Anchor, Codec::H264, 2, 0),
            (FrameKind::Delta, Codec::Hevc, 0, 1),
        ] {
            let frame = Frame {
                id: 7,
                codec,
                kind,
                region: None,
                detail: None,
                data: Bytes::from_static(&[0, 0, 0, 1, 0x65]),
            };
            assert_eq!(
                &frame.encode()[..],
                &[FRAME, 0, 0, 0, 7, flags, byte, 0, 0, 0, 1, 0x65][..]
            );
        }
        let zoomed = Frame {
            id: 7,
            codec: Codec::H264,
            kind: FrameKind::Delta,
            detail: None,
            region: Some(Region {
                x: 1.0,
                y: 2.0,
                width: 0.5,
                height: -2.0,
            }),
            data: Bytes::from_static(&[0, 0, 0, 1, 0x41]),
        };
        assert_eq!(
            &zoomed.encode()[..],
            &[
                FRAME, 0, 0, 0, 7, 4, 0, 0x3f, 0x80, 0, 0, 0x40, 0, 0, 0, 0x3f, 0, 0, 0, 0xc0, 0,
                0, 0, 0, 0, 0, 1, 0x41
            ][..]
        );
    }

    #[test]
    fn a_frame_reads_back_as_it_was_written_and_a_broken_one_not_at_all() {
        let picture = Bytes::from_static(&[0, 0, 0, 1, 0x65]);
        for (kind, codec, region) in [
            (FrameKind::Key, Codec::H264, None),
            (FrameKind::Anchor, Codec::Hevc, None),
            (
                FrameKind::Delta,
                Codec::H264,
                Some(Region {
                    x: 1.0,
                    y: 2.0,
                    width: 0.5,
                    height: -2.0,
                }),
            ),
        ] {
            let frame = Frame {
                id: u32::MAX,
                codec,
                kind,
                region,
                detail: Some(detail::Update::clear(8, [1920, 1080], &[[10, 20, 32, 48]])),
                data: picture.clone(),
            };
            assert_eq!(Frame::decode(&frame.encode()), Some(frame));
        }
        let regional = Frame {
            id: 7,
            codec: Codec::H264,
            kind: FrameKind::Delta,
            detail: None,
            region: Some(Region {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            }),
            data: picture,
        }
        .encode();
        for broken in [
            regional.slice(..FRAME_HEADER + REGION_BYTES),
            regional.slice(..FRAME_HEADER + 3),
            Bytes::from_static(&[FRAME, 0, 0, 0, 7, 1, 9, 0, 0, 0, 1, 0x65]),
            Bytes::from_static(&[JSON, b'{', b'}', 0, 0, 0, 0, 0]),
        ] {
            assert_eq!(Frame::decode(&broken), None);
        }
    }
}
