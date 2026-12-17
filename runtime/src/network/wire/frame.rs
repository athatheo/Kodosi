use std::net::SocketAddr;

use bytes::{Buf as _, Bytes, BytesMut};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{
    METADATA_LIMIT, RAW_BATCH_LIMIT, RAW_CHUNK_LIMIT, Result, TerminalControl, decode_control,
    decode_metadata, encode_control, encode_metadata, invalid, packing,
};
use crate::{
    terminal::{CellPixels, TerminalMetadata},
    text::Text,
};

const INPUT_PREFIX: usize = size_of::<u64>() + size_of::<u32>();
const FRAME_LIMIT: usize = padded(HEADER + INPUT_PREFIX + super::TERMINAL_INPUT_MAX_BYTES);
pub(crate) const KEYFRAME_PART: usize = 32 * 1024;
pub(crate) const PIPE_PART: usize = 32 * 1024;
pub(crate) const MOST_DIRECT_ADDRESSES: usize = 16;
#[cfg(feature = "host")]
pub(crate) const OUTPUT_FRAME: usize = 32 * 1024;
pub(crate) const FILE_PART: usize = 32 * 1024 - HEADER - 24;
const CALL_REQUEST: usize = 64 * 1024;
pub(crate) const CALL_ANSWER: usize = 512 * 1024;
const CONTROL_LIMIT: usize = 32 * 1024;
const HEADER: usize = 7;
const OUTPUT_HEADER: usize = HEADER + 9;
#[cfg(feature = "host")]
const PACK_FROM: usize = 256;
const UNPACKED_OUTPUT_LIMIT: usize = RAW_BATCH_LIMIT * (4 + RAW_CHUNK_LIMIT);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Accept {
    pub protocol_version: u32,
    pub session_id: Uuid,
    pub incarnation_id: Uuid,
    pub host_device_id: String,
    pub canvas_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Refuse {
    pub code: String,
    pub message: Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct End {
    pub final_sequence: u64,
    pub reason: Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ControlResult {
    pub request_id: Uuid,
    pub accepted: bool,
    pub message: Option<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FileOffer {
    pub id: Uuid,
    pub size: u64,
    pub sha256: String,
    pub name: String,
    #[serde(rename = "use")]
    pub to: FileUse,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub following: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FileUse {
    Paste,
    Canvas,
    Page,
    Dosi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FileStep {
    Receiving,
    Done,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FileArrival {
    pub id: Uuid,
    pub received: u64,
    pub at: u64,
    pub step: FileStep,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) enum Frame {
    Accept(Accept),
    Refuse(Refuse),
    Keyframe {
        next_sequence: u64,
        more: bool,
        part: Bytes,
    },
    Output {
        first_sequence: u64,
        chunks: Vec<Bytes>,
    },
    Resize {
        rows: u16,
        cols: u16,
        cell: CellPixels,
        at_sequence: u64,
    },
    Metadata(TerminalMetadata),
    Heartbeat {
        number: u32,
        next_sequence: u64,
    },
    End(End),
    Ack {
        received: u64,
    },
    Input {
        offset: u64,
        heartbeat: u32,
        bytes: Bytes,
    },
    Control {
        request_id: Uuid,
        control: TerminalControl,
    },
    Refresh,
    InputAck {
        offset: u64,
    },
    ControlResult(ControlResult),
    Request(Value),
    Answer(Value),
    ControlValue {
        request_id: Uuid,
        value: Value,
    },
    CanvasPart {
        request_id: Uuid,
        more: bool,
        part: Bytes,
    },
    File(FileOffer),
    FilePart {
        id: Uuid,
        offset: u64,
        bytes: Bytes,
    },
    FileArrival(FileArrival),
    PipeOpen {
        pipe: Uuid,
        key: String,
        name: String,
    },
    PipeData {
        pipe: Uuid,
        more: bool,
        part: Bytes,
    },
    PipeClose {
        pipe: Uuid,
    },
    PathOffer {
        addresses: Vec<SocketAddr>,
    },
    PathAnswer {
        addresses: Vec<SocketAddr>,
    },
    MediaOffer {
        pipe: Uuid,
        flow: u16,
    },
}

fn pipe_id(body: &[u8]) -> Result<Uuid> {
    Uuid::from_slice(&body[..16]).map_err(|_| invalid("Document frame is invalid."))
}

#[cfg(feature = "host")]
pub(crate) fn answer_fits(value: &Value) -> bool {
    value.is_object() && serde_json::to_vec(value).is_ok_and(|body| body.len() <= CALL_ANSWER)
}

impl Frame {
    pub(crate) const fn carries_output(&self) -> bool {
        matches!(
            self,
            Self::Keyframe { .. }
                | Self::Output { .. }
                | Self::PipeData { .. }
                | Self::CanvasPart { .. }
        )
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        match self {
            Self::Accept(accept) => framed(2, &[&serde_json::to_vec(accept)?]),
            Self::Refuse(refuse) => framed(3, &[&serde_json::to_vec(refuse)?]),
            Self::Keyframe {
                next_sequence,
                more,
                part,
            } => {
                if part.len() > KEYFRAME_PART {
                    return Err(invalid("Terminal snapshot part exceeds its bound."));
                }
                framed(4, &[&next_sequence.to_be_bytes(), &[u8::from(*more)], part])
            }
            Self::Output {
                first_sequence,
                chunks,
            } => encode_output(*first_sequence, chunks),
            Self::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            } => framed(
                6,
                &[
                    &rows.to_be_bytes(),
                    &cols.to_be_bytes(),
                    &cell.width.to_be_bytes(),
                    &cell.height.to_be_bytes(),
                    &at_sequence.to_be_bytes(),
                ],
            ),
            Self::Metadata(metadata) => framed(7, &[&encode_metadata(metadata)?]),
            Self::Heartbeat {
                number,
                next_sequence,
            } => framed(8, &[&number.to_be_bytes(), &next_sequence.to_be_bytes()]),
            Self::End(end) => framed(9, &[&serde_json::to_vec(end)?]),
            Self::Ack { received } => framed(10, &[&received.to_be_bytes()]),
            Self::Input {
                offset,
                heartbeat,
                bytes,
            } => {
                if bytes.is_empty() || bytes.len() > super::TERMINAL_INPUT_MAX_BYTES {
                    return Err(invalid("Terminal input exceeds its chunk limit."));
                }
                framed(
                    11,
                    &[&offset.to_be_bytes(), &heartbeat.to_be_bytes(), bytes],
                )
            }
            Self::Control {
                request_id,
                control,
            } => {
                if matches!(control, TerminalControl::Input { .. }) {
                    return Err(invalid("Terminal input uses its own frame."));
                }
                let body = encode_control(control)?;
                if body.len() > CONTROL_LIMIT {
                    return Err(invalid("Terminal control exceeds its bound."));
                }
                framed(12, &[request_id.as_bytes(), &body])
            }
            Self::Refresh => framed(13, &[]),
            Self::InputAck { offset } => framed(14, &[&offset.to_be_bytes()]),
            Self::ControlResult(result) => framed(15, &[&serde_json::to_vec(result)?]),
            Self::Request(request) => framed(16, &[&call_json(request, CALL_REQUEST)?]),
            Self::Answer(answer) => framed(17, &[&call_json(answer, CALL_ANSWER)?]),
            Self::ControlValue { request_id, value } => framed(
                18,
                &[request_id.as_bytes(), &call_json(value, CALL_ANSWER)?],
            ),
            Self::CanvasPart {
                request_id,
                more,
                part,
            } => {
                if part.is_empty() || part.len() > PIPE_PART {
                    return Err(invalid("A canvas answer part is invalid."));
                }
                framed(28, &[request_id.as_bytes(), &[u8::from(*more)], part])
            }
            Self::File(offer) => framed(19, &[&serde_json::to_vec(offer)?]),
            Self::FilePart { id, offset, bytes } => {
                if bytes.is_empty() || bytes.len() > FILE_PART {
                    return Err(invalid("A file part exceeds its bound."));
                }
                framed(20, &[id.as_bytes(), &offset.to_be_bytes(), bytes])
            }
            Self::FileArrival(arrival) => framed(21, &[&serde_json::to_vec(arrival)?]),
            Self::PipeOpen { pipe, key, name } => {
                let body = serde_json::to_vec(&(key, name))?;
                if body.len() > CONTROL_LIMIT {
                    return Err(invalid("Terminal control exceeds its bound."));
                }
                framed(22, &[pipe.as_bytes(), &body])
            }
            Self::PipeData { pipe, more, part } => {
                if part.len() > PIPE_PART {
                    return Err(invalid("Document part exceeds its bound."));
                }
                framed(23, &[pipe.as_bytes(), &[u8::from(*more)], part])
            }
            Self::PipeClose { pipe } => framed(24, &[pipe.as_bytes()]),
            Self::PathOffer { addresses } => framed(25, &[&path_addresses(addresses)?]),
            Self::PathAnswer { addresses } => framed(26, &[&path_addresses(addresses)?]),
            Self::MediaOffer { pipe, flow } => framed(27, &[pipe.as_bytes(), &flow.to_be_bytes()]),
        }
    }

    pub(crate) fn take(buffer: &mut BytesMut) -> Result<Option<(Self, usize)>> {
        if buffer.len() < 3 {
            return Ok(None);
        }
        let length = 3 + read24(buffer, 0);
        if !(HEADER..=FRAME_LIMIT).contains(&length) {
            return Err(invalid("Terminal frame has an invalid length."));
        }
        if buffer.len() < length {
            return Ok(None);
        }
        let kind = buffer[3];
        let size = read24(buffer, 4);
        if HEADER + size > length || buffer[HEADER + size..length].iter().any(|byte| *byte != 0) {
            return Err(invalid("Terminal frame has an invalid body."));
        }
        let frame = Self::decode(kind, &buffer[HEADER..HEADER + size])?;
        buffer.advance(length);
        Ok(Some((frame, length)))
    }

    fn decode(kind: u8, body: &[u8]) -> Result<Self> {
        let json = |limit: usize| {
            if body.len() > limit {
                Err(invalid("Terminal frame exceeds its bound."))
            } else {
                Ok(body)
            }
        };
        Ok(match kind {
            2 => Self::Accept(serde_json::from_slice(json(4096)?)?),
            3 => Self::Refuse(serde_json::from_slice(json(4096)?)?),
            4 => {
                if body.len() < 9 || body.len() > 9 + KEYFRAME_PART || body[8] > 1 {
                    return Err(invalid("Terminal snapshot part is invalid."));
                }
                Self::Keyframe {
                    next_sequence: read64(body, 0),
                    more: body[8] == 1,
                    part: Bytes::copy_from_slice(&body[9..]),
                }
            }
            5 => decode_output(body)?,
            6 => {
                exact(body, 20)?;
                Self::Resize {
                    rows: u16::from_be_bytes([body[0], body[1]]),
                    cols: u16::from_be_bytes([body[2], body[3]]),
                    cell: CellPixels {
                        width: read32(body, 4),
                        height: read32(body, 8),
                    },
                    at_sequence: read64(body, 12),
                }
            }
            7 => Self::Metadata(decode_metadata(json(METADATA_LIMIT)?)?),
            8 => {
                exact(body, 12)?;
                Self::Heartbeat {
                    number: read32(body, 0),
                    next_sequence: read64(body, 4),
                }
            }
            9 => Self::End(serde_json::from_slice(json(4096)?)?),
            10 => {
                exact(body, 8)?;
                Self::Ack {
                    received: read64(body, 0),
                }
            }
            11 => {
                if body.len() <= INPUT_PREFIX
                    || body.len() > INPUT_PREFIX + super::TERMINAL_INPUT_MAX_BYTES
                {
                    return Err(invalid("Terminal input frame is invalid."));
                }
                Self::Input {
                    offset: read64(body, 0),
                    heartbeat: read32(body, 8),
                    bytes: Bytes::copy_from_slice(&body[INPUT_PREFIX..]),
                }
            }
            12 => {
                if body.len() < 16 || body.len() > 16 + CONTROL_LIMIT {
                    return Err(invalid("Terminal control frame is invalid."));
                }
                let request_id = Uuid::from_slice(&body[..16])
                    .map_err(|_| invalid("Terminal control frame is invalid."))?;
                let control = decode_control(&body[16..])?;
                if matches!(control, TerminalControl::Input { .. }) {
                    return Err(invalid("Terminal input uses its own frame."));
                }
                Self::Control {
                    request_id,
                    control,
                }
            }
            13 => {
                exact(body, 0)?;
                Self::Refresh
            }
            14 => {
                exact(body, 8)?;
                Self::InputAck {
                    offset: read64(body, 0),
                }
            }
            15 => Self::ControlResult(serde_json::from_slice(json(4096)?)?),
            16 => Self::Request(call_value(json(CALL_REQUEST)?)?),
            17 => Self::Answer(call_value(json(CALL_ANSWER)?)?),
            18 => {
                if body.len() < 16 || body.len() > 16 + CALL_ANSWER {
                    return Err(invalid("Terminal control answer is invalid."));
                }
                Self::ControlValue {
                    request_id: Uuid::from_slice(&body[..16])
                        .map_err(|_| invalid("Terminal control answer is invalid."))?,
                    value: call_value(&body[16..])?,
                }
            }
            19 => Self::File(serde_json::from_slice(json(1024)?)?),
            20 => {
                if body.len() <= 24 || body.len() > 24 + FILE_PART {
                    return Err(invalid("A file part is invalid."));
                }
                Self::FilePart {
                    id: Uuid::from_slice(&body[..16])
                        .map_err(|_| invalid("A file part is invalid."))?,
                    offset: read64(body, 16),
                    bytes: Bytes::copy_from_slice(&body[24..]),
                }
            }
            21 => Self::FileArrival(serde_json::from_slice(json(4096)?)?),
            22 => {
                if body.len() < 16 || body.len() > 16 + CONTROL_LIMIT {
                    return Err(invalid("Document open frame is invalid."));
                }
                let (key, name) = serde_json::from_slice(&body[16..])?;
                Self::PipeOpen {
                    pipe: pipe_id(body)?,
                    key,
                    name,
                }
            }
            23 => {
                if body.len() < 17 || body.len() > 17 + PIPE_PART || body[16] > 1 {
                    return Err(invalid("Document part is invalid."));
                }
                Self::PipeData {
                    pipe: pipe_id(body)?,
                    more: body[16] == 1,
                    part: Bytes::copy_from_slice(&body[17..]),
                }
            }
            24 => {
                exact(body, 16)?;
                Self::PipeClose {
                    pipe: pipe_id(body)?,
                }
            }
            25 => Self::PathOffer {
                addresses: read_path_addresses(json(CONTROL_LIMIT)?)?,
            },
            26 => Self::PathAnswer {
                addresses: read_path_addresses(json(CONTROL_LIMIT)?)?,
            },
            27 => {
                exact(body, 18)?;
                Self::MediaOffer {
                    pipe: pipe_id(body)?,
                    flow: u16::from_be_bytes([body[16], body[17]]),
                }
            }
            28 => {
                if body.len() <= 17 || body.len() > 17 + PIPE_PART || body[16] > 1 {
                    return Err(invalid("A canvas answer part is invalid."));
                }
                Self::CanvasPart {
                    request_id: Uuid::from_slice(&body[..16])
                        .map_err(|_| invalid("Terminal control answer is invalid."))?,
                    more: body[16] == 1,
                    part: Bytes::copy_from_slice(&body[17..]),
                }
            }
            _ => return Err(invalid("Unsupported terminal frame.")),
        })
    }
}

fn path_addresses(addresses: &[SocketAddr]) -> Result<Vec<u8>> {
    if addresses.len() > MOST_DIRECT_ADDRESSES {
        return Err(invalid("Terminal control exceeds its bound."));
    }
    Ok(serde_json::to_vec(addresses)?)
}

fn read_path_addresses(body: &[u8]) -> Result<Vec<SocketAddr>> {
    let addresses: Vec<SocketAddr> = serde_json::from_slice(body)?;
    if addresses.len() > MOST_DIRECT_ADDRESSES {
        return Err(invalid("Direct path frame is invalid."));
    }
    Ok(addresses)
}

#[cfg(feature = "host")]
pub(crate) fn pack_canvas_read(value: &Value) -> Result<Bytes> {
    let json = call_json(value, CALL_ANSWER)?;
    let mut packed = vec![0; CALL_ANSWER];
    let size = packing::pack_output(&json, &mut packed)?
        .ok_or_else(|| invalid("A canvas answer exceeds its bound."))?;
    packed.truncate(size);
    Ok(packed.into_boxed_slice().into())
}

pub(crate) fn unpack_canvas_read(packed: &[u8]) -> Result<Value> {
    call_value(&packing::unpack(packed, CALL_ANSWER)?)
}

fn call_json(value: &Value, limit: usize) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(value)?;
    if !value.is_object() || body.len() > limit {
        return Err(invalid(
            "The message to the other computer exceeds its bound.",
        ));
    }
    Ok(body)
}

fn call_value(body: &[u8]) -> Result<Value> {
    let value: Value = serde_json::from_slice(body)?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(invalid("The other computer sent an invalid message."))
    }
}

fn framed(kind: u8, parts: &[&[u8]]) -> Result<Vec<u8>> {
    let size = HEADER + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut frame = Vec::with_capacity(padded(size));
    frame.resize(HEADER, 0);
    for part in parts {
        frame.extend_from_slice(part);
    }
    finish_frame(kind, frame)
}

fn finish_frame(kind: u8, mut frame: Vec<u8>) -> Result<Vec<u8>> {
    let length = padded(frame.len());
    if length > FRAME_LIMIT {
        return Err(invalid("Terminal frame exceeds its bound."));
    }
    let body = u24(frame.len() - HEADER)?;
    frame[..3].copy_from_slice(&u24(length - 3)?);
    frame[3] = kind;
    frame[4..HEADER].copy_from_slice(&body);
    frame.resize(length, 0);
    Ok(frame)
}

fn encode_output(first_sequence: u64, chunks: &[Bytes]) -> Result<Vec<u8>> {
    if chunks.is_empty()
        || chunks.len() > RAW_BATCH_LIMIT
        || chunks.iter().any(|chunk| chunk.len() > RAW_CHUNK_LIMIT)
    {
        return Err(invalid("Terminal output batch exceeds its bound."));
    }
    let size = chunks.iter().map(|chunk| 4 + chunk.len()).sum::<usize>();
    let mut plain = Vec::with_capacity(padded(OUTPUT_HEADER + size));
    plain.resize(OUTPUT_HEADER, 0);
    for chunk in chunks {
        plain.extend_from_slice(
            &u32::try_from(chunk.len())
                .map_err(|_| invalid("Terminal output chunk is too large."))?
                .to_be_bytes(),
        );
        plain.extend_from_slice(chunk);
    }
    #[cfg(feature = "host")]
    if size >= PACK_FROM {
        let limit = (plain.len() - 1) & !padding_mask(plain.len() - 1);
        let mut packed = vec![0; limit.min(FRAME_LIMIT)];
        if let Some(used) =
            packing::pack_output(&plain[OUTPUT_HEADER..], &mut packed[OUTPUT_HEADER..])?
        {
            packed.truncate(OUTPUT_HEADER + used);
            packed[OUTPUT_HEADER - 1] = 1;
            plain = packed;
        }
    }
    plain[HEADER..HEADER + 8].copy_from_slice(&first_sequence.to_be_bytes());
    finish_frame(5, plain)
}

fn decode_output(body: &[u8]) -> Result<Frame> {
    if body.len() < 9 || body[8] > 1 {
        return Err(invalid("Terminal output frame is invalid."));
    }
    let plain = if body[8] == 1 {
        packing::unpack(&body[9..], UNPACKED_OUTPUT_LIMIT)?
    } else {
        body[9..].to_vec()
    };
    let plain = Bytes::from(plain);
    let mut chunks = Vec::new();
    let mut at = 0;
    while at < plain.len() {
        if plain.len() - at < 4 || chunks.len() == RAW_BATCH_LIMIT {
            return Err(invalid("Terminal output frame is invalid."));
        }
        let size = read32(&plain, at) as usize;
        at += 4;
        if size > RAW_CHUNK_LIMIT || plain.len() - at < size {
            return Err(invalid("Terminal output frame is invalid."));
        }
        chunks.push(plain.slice(at..at + size));
        at += size;
    }
    if chunks.is_empty() {
        return Err(invalid("Terminal output frame is empty."));
    }
    Ok(Frame::Output {
        first_sequence: read64(body, 0),
        chunks,
    })
}

pub(crate) const fn padded(length: usize) -> usize {
    let mask = padding_mask(length);
    (length + mask) & !mask
}

const fn padding_mask(length: usize) -> usize {
    if length <= 1024 {
        return 63;
    }
    let exponent = length.ilog2();
    let bits = exponent.bit_width();
    (1usize << (exponent - bits)) - 1
}

fn u24(value: usize) -> Result<[u8; 3]> {
    let bytes = u32::try_from(value)
        .ok()
        .filter(|value| *value < 1 << 24)
        .ok_or_else(|| invalid("Terminal frame exceeds its bound."))?
        .to_be_bytes();
    Ok([bytes[1], bytes[2], bytes[3]])
}

fn read24(bytes: &[u8], at: usize) -> usize {
    usize::from(bytes[at]) << 16 | usize::from(bytes[at + 1]) << 8 | usize::from(bytes[at + 2])
}

fn read32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn read64(bytes: &[u8], at: usize) -> u64 {
    let mut value = [0; 8];
    value.copy_from_slice(&bytes[at..at + 8]);
    u64::from_be_bytes(value)
}

fn exact(body: &[u8], length: usize) -> Result<()> {
    (body.len() == length).ok_or_else(|| invalid("Terminal frame has an invalid body."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::strategy::Strategy as _;

    fn round_trip(frame: &Frame) -> Frame {
        let mut encoded = BytesMut::from(frame.encode().unwrap().as_slice());
        let length = encoded.len();
        encoded.extend_from_slice(b"next");
        let (decoded, used) = Frame::take(&mut encoded).unwrap().unwrap();
        assert_eq!((used, encoded.as_ref()), (length, &b"next"[..]));
        decoded
    }

    proptest::proptest! {
        #[test]
        fn terminal_writes_survive_batching_compression_and_fragmentation(
            first_sequence in proptest::num::u64::ANY,
            writes in proptest::collection::vec(proptest::prop_oneof![
                proptest::collection::vec(proptest::num::u8::ANY, 1..128),
                (1..2048usize).prop_map(|size| vec![b'x'; size]),
            ], 1..12),
            cut in 0..4096usize,
        ) {
            let chunks: Vec<_> = writes.into_iter().map(Bytes::from).collect();
            let frame = Frame::Output { first_sequence, chunks: chunks.clone() };
            let encoded = frame.encode().unwrap();
            if encoded[OUTPUT_HEADER - 1] == 1 {
                let raw_size = chunks.iter().map(|chunk| 4 + chunk.len()).sum::<usize>();
                assert!(encoded.len() < padded(OUTPUT_HEADER + raw_size));
            }
            let cut = cut % encoded.len();
            let mut received = BytesMut::from(&encoded[..cut]);
            assert!(Frame::take(&mut received).unwrap().is_none());
            assert_eq!(received, &encoded[..cut]);
            received.extend_from_slice(&encoded[cut..]);
            let next = Frame::Ack { received: first_sequence }.encode().unwrap();
            received.extend_from_slice(&next);
            let (decoded, used) = Frame::take(&mut received).unwrap().unwrap();
            assert_eq!(used, encoded.len());
            assert_eq!(received, next);
            let Frame::Output { first_sequence: start, chunks: actual } = decoded else {
                panic!("lost terminal output");
            };
            assert_eq!(start, first_sequence);
            assert_eq!(actual, chunks);
        }
    }

    #[test]
    fn a_maximum_paste_fits_with_its_header_and_padding() {
        let limit = crate::terminal::TERMINAL_INPUT_MAX_BYTES;
        let paste = |n| Frame::Input {
            offset: 0,
            heartbeat: 4,
            bytes: Bytes::from(vec![b'x'; n]),
        };
        assert!(
            matches!(round_trip(&paste(limit)), Frame::Input { bytes, .. } if bytes.len() == limit)
        );
        assert!(paste(limit + 1).encode().is_err());
    }

    #[test]
    fn a_compact_input_uses_the_same_wire_layout_and_leaves_the_next_record_in_place() {
        let input = Frame::Input {
            offset: 2,
            heartbeat: 7,
            bytes: Bytes::from_static(b"\x03"),
        };
        let mut expected = vec![
            0, 0, 61, 11, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 7, 3,
        ];
        expected.resize(64, 0);
        assert_eq!(input.encode().unwrap(), expected);

        let mut buffer = BytesMut::from(expected.as_slice());
        let ack = Frame::Ack { received: 9 }.encode().unwrap();
        buffer.extend_from_slice(&ack);
        let next = buffer[expected.len()..].as_ptr();
        let (decoded, size) = Frame::take(&mut buffer).unwrap().unwrap();
        assert_eq!(size, expected.len());
        assert!(
            matches!(decoded, Frame::Input { offset: 2, heartbeat: 7, bytes } if bytes.as_ref() == b"\x03")
        );
        assert_eq!(buffer.as_ptr(), next);
        assert_eq!(buffer, ack);
    }

    #[cfg(feature = "host")]
    #[test]
    fn live_output_still_decodes_as_one_bounded_raw_deflate_stream() {
        let data = b"\x1b[36mworking\x1b[0m\r\n".repeat(1024);
        let frame = Frame::Output {
            first_sequence: 42,
            chunks: vec![Bytes::copy_from_slice(&data)],
        };
        let encoded = frame.encode().unwrap();
        assert_eq!(encoded[OUTPUT_HEADER - 1], 1);
        let end = HEADER + read24(&encoded, 4);
        let mut raw = packing::unpack(&encoded[OUTPUT_HEADER..end], data.len() + 4).unwrap();
        assert_eq!(raw.split_off(4), data);
        assert_eq!(raw, u32::try_from(data.len()).unwrap().to_be_bytes());
        assert!(
            matches!(round_trip(&frame), Frame::Output { first_sequence: 42, chunks } if chunks.len() == 1 && chunks[0] == data)
        );
    }

    #[test]
    fn a_frame_is_complete_only_with_all_its_bytes_and_zero_padding() {
        let encoded = Frame::Ack { received: 5 }.encode().unwrap();
        for cut in 0..encoded.len() {
            let mut partial = BytesMut::from(&encoded[..cut]);
            assert!(Frame::take(&mut partial).unwrap().is_none());
            assert_eq!(partial, &encoded[..cut]);
        }
        for index in HEADER + 8..encoded.len() {
            let mut damaged = BytesMut::from(encoded.as_slice());
            damaged[index] = 1;
            assert!(Frame::take(&mut damaged).is_err());
        }
        assert!(Frame::take(&mut BytesMut::from(&[0, 0, 1, 10][..])).is_err());
        assert!(
            Frame::Control {
                request_id: Uuid::now_v7(),
                control: TerminalControl::Input { bytes: vec![1] },
            }
            .encode()
            .is_err()
        );
    }

    #[test]
    fn a_change_of_the_agent_travels_as_a_control() {
        let request_id = Uuid::now_v7();
        let change = crate::agents::AgentSettings {
            model: Some("sonnet".to_owned()),
            permissions: Some(crate::agents::Permissions::Auto),
            ..crate::agents::AgentSettings::default()
        };
        let decoded = round_trip(&Frame::Control {
            request_id,
            control: TerminalControl::Agent {
                change: Box::new(change.clone()),
            },
        });
        assert!(matches!(
            decoded,
            Frame::Control { request_id: id, control: TerminalControl::Agent { change: got } }
                if id == request_id && *got == change
        ));
        for change in [
            crate::agents::AgentSettings::default(),
            crate::agents::AgentSettings {
                model: Some("opus\r/exit".to_owned()),
                ..crate::agents::AgentSettings::default()
            },
        ] {
            assert!(
                Frame::Control {
                    request_id,
                    control: TerminalControl::Agent {
                        change: Box::new(change),
                    },
                }
                .encode()
                .is_err()
            );
        }
    }

    #[test]
    fn padding_hides_small_differences_and_adds_at_most_an_eighth() {
        assert_eq!(
            (padded(1), padded(64), padded(65), padded(1024)),
            (64, 64, 128, 1024)
        );
        for length in 1025..=FRAME_LIMIT {
            let bucket = padded(length);
            assert!(
                bucket >= length && bucket - length <= length / 8,
                "{length}"
            );
            assert_eq!(padded(bucket), bucket);
            assert!(padded(length - 1) <= bucket);
        }
        assert_eq!(padded(1025), padded(1030));
    }
}
