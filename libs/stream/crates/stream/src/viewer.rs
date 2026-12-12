use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
};

use bytes::{BufMut, Bytes, BytesMut};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{Codec, FrameKind, Region};

pub const JSON: u8 = 0;
pub const FRAME: u8 = 1;
pub const UNCHANGED: u8 = 2;
const FRAME_HEADER: usize = 1 + 4 + 1 + 1;
pub(crate) const KEY: u8 = 1;
pub(crate) const ANCHOR: u8 = 2;
const REGION: u8 = 4;
const REGION_BYTES: usize = 4 * 4;

// State can overtake unread pictures. A lock screen or tab switch
// must discard those pictures and free the slots for the next source.
#[derive(Default)]
pub struct Pictures(Mutex<VecDeque<Bytes>>);

impl Pictures {
    pub fn retire(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub fn queued(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    pub fn push(&self, message: Bytes) -> bool {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if queue.len() >= crate::flow::QUEUED_MOST {
            return false;
        }
        queue.push_back(message);
        true
    }

    pub fn take(&self) -> Option<Bytes> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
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
    pub data: Bytes,
}

impl Frame {
    pub fn encode(&self) -> Bytes {
        let mut message = BytesMut::with_capacity(FRAME_HEADER + REGION_BYTES + self.data.len());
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
        message.put_u8(flags);
        message.put_u8(self.codec.wire());
        if let Some(region) = self.region {
            for value in [region.x, region.y, region.width, region.height] {
                message.put_f32(value as f32);
            }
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
        (message.len() > start).then(|| Self {
            id,
            codec,
            kind,
            region,
            data: message.slice(start..),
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

#[cfg(test)]
mod tests {
    use super::*;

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
                data: picture.clone(),
            };
            assert_eq!(Frame::decode(&frame.encode()), Some(frame));
        }
        let regional = Frame {
            id: 7,
            codec: Codec::H264,
            kind: FrameKind::Delta,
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
