//! Ten milliseconds of stereo Opus per packet. The stream identifies a
//! single listening interval, even if a tab is reselected on the same pipe.
use bytes::{BufMut, Bytes, BytesMut};

use crate::viewer;

pub const RATE: usize = 48_000;
pub const FRAMES: usize = RATE / 100;
pub const SAMPLES: usize = FRAMES * 2;
pub const MAX_BYTES: usize = 500;
/// Keep space for control and video when audio would be delayed by 40 ms.
pub const MAX_QUEUED: usize = 4;
const HEADER: usize = 1 + 4 + 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub stream: u32,
    pub number: u32,
    pub opus: Bytes,
}

impl Packet {
    pub fn encoded_len(&self) -> usize {
        HEADER + self.opus.len()
    }

    pub fn for_listener(&self, stream: u32) -> Bytes {
        let mut message = BytesMut::with_capacity(self.encoded_len());
        self.write(&mut message, stream);
        message.freeze()
    }

    pub fn write_to(&self, message: &mut impl BufMut) {
        self.write(message, self.stream);
    }

    fn write(&self, message: &mut impl BufMut, stream: u32) {
        message.put_u8(viewer::SOUND);
        message.put_u32(stream);
        message.put_u32(self.number);
        message.put_slice(&self.opus);
    }

    pub fn decode(message: &Bytes) -> Option<Self> {
        if message.first() != Some(&viewer::SOUND)
            || !(HEADER + 1..=HEADER + MAX_BYTES).contains(&message.len())
        {
            return None;
        }
        Some(Self {
            stream: u32::from_be_bytes(message[1..5].try_into().ok()?),
            number: u32::from_be_bytes(message[5..9].try_into().ok()?),
            opus: message.slice(HEADER..),
        })
    }
}

#[cfg(feature = "sound")]
mod codec;
#[cfg(feature = "sound")]
pub use codec::{Encoder, Playback};
