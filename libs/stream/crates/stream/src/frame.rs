use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::{Codec, detail::Update};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Delta,
    Key,
    Anchor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Encoded {
    pub codec: Codec,
    pub kind: FrameKind,
    pub mark: Option<u64>,
    pub region: Option<Region>,
    pub detail: Option<Update>,
    pub data: Bytes,
}

impl Encoded {
    pub fn is_tile(&self) -> bool {
        self.detail.as_ref().is_some_and(Update::is_tile)
    }

    pub fn payload_len(&self) -> usize {
        self.data.len()
            + self
                .detail
                .as_ref()
                .map_or(0, |update| 4 + update.bytes().len())
    }

    pub fn write_payload(&self, buffer: &mut impl bytes::BufMut) {
        if let Some(update) = &self.detail {
            update.write(buffer);
        }
        buffer.put_slice(&self.data);
    }

    pub fn read_payload(mut data: Bytes, extended: bool) -> Option<(Option<Update>, Bytes)> {
        let detail = if extended {
            Some(Update::read(&mut data)?)
        } else {
            None
        };
        (data.is_empty() == detail.as_ref().is_some_and(Update::is_tile)).then_some((detail, data))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
