use bytes::Buf;

use super::{
    AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Bytes, Error, MAX_FRAME, Result, Serialize,
    Value, WRITE_TIMEOUT, io, json, terminal,
};

pub(super) const CHECKPOINT: u8 = 1;
pub(super) const DATA: u8 = 2;
pub(super) const CONTROL: u8 = 3;
pub(super) const INPUT: u8 = 4;
pub(super) const RESIZE: u8 = 5;
pub(super) const INPUT_ACK: u8 = 6;
pub(super) const REFRESH: u8 = 7;

const STALE: u8 = 2;
const TAKEN: u8 = 3;
const FAILED: u8 = 4;
const RESTART: u8 = 5;
pub(super) const VIDEO_FRAME_MAX: usize = crate::canvas::MOST_PIPE_FRAME + 1;

#[derive(Debug)]
pub enum TerminalFrame {
    InputAck {
        accepted: bool,
        ended: bool,
        shown: bool,
        message: Option<crate::text::Text>,
    },
    Checkpoint {
        bytes: Bytes,
        console: bool,
        next_sequence: u64,
    },
    Data {
        bytes: Bytes,
        sequence: u64,
    },
    Resize {
        rows: u16,
        cols: u16,
        cell: terminal::CellPixels,
        at_sequence: u64,
    },
    Closed {
        reason: crate::text::Text,
        final_sequence: u64,
    },
    Answer(Value),
}
pub(super) const TERMINAL_FRAME_MAX: usize = terminal::TERMINAL_SNAPSHOT_MAX_BYTES + 10;

pub(super) async fn write_checkpoint<W: AsyncWrite + Unpin>(
    writer: &mut W,
    checkpoint: &terminal::Checkpoint,
    next: u64,
) -> Result<()> {
    let mut header = [0; 10];
    header[0] = CHECKPOINT;
    header[1..9].copy_from_slice(&next.to_be_bytes());
    header[9] = u8::from(checkpoint.console);
    write_parts(writer, &header, checkpoint.snapshot()).await
}

pub(super) async fn write_data<W: AsyncWrite + Unpin>(
    writer: &mut W,
    sequence: u64,
    data: &[u8],
) -> Result<()> {
    let mut header = [0; 9];
    header[0] = DATA;
    header[1..].copy_from_slice(&sequence.to_be_bytes());
    write_parts(writer, &header, data).await
}

pub(super) fn resize_frame(
    rows: u16,
    cols: u16,
    cell: terminal::CellPixels,
    at_sequence: u64,
) -> Result<Vec<u8>> {
    control_frame(&json!({"type":"resize","rows":rows,"cols":cols,
        "cellWidthPixels":cell.width,"cellHeightPixels":cell.height,"atSequence":at_sequence}))
}

pub(super) fn input_ack_frame(result: &Result<()>) -> Result<Vec<u8>> {
    let mut frame = Vec::with_capacity(128);
    frame.push(INPUT_ACK);
    serde_json::to_writer(
        &mut frame,
        &json!({
            "accepted": result.is_ok(),
            "ended": matches!(result, Err(Error::Stopped | Error::NotFound)),
            "shown": matches!(result, Err(Error::Unsent(_))),
            "message": result.as_ref().err().map(Error::text),
        }),
    )?;
    Ok(frame)
}

pub(super) fn control_frame(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(256);
    bytes.push(CONTROL);
    serde_json::to_writer(&mut bytes, value)?;
    Ok(bytes)
}
pub async fn read_terminal<R: AsyncRead + Unpin>(
    reader: &mut FrameReader<R>,
) -> Result<TerminalFrame> {
    let bytes = read_frame(reader).await?;
    match bytes.first() {
        Some(&CHECKPOINT) if bytes.len() > 10 => Ok(TerminalFrame::Checkpoint {
            next_sequence: u64::from_be_bytes(
                bytes[1..9]
                    .try_into()
                    .map_err(|_| Error::Invalid("invalid checkpoint sequence".into()))?,
            ),
            console: match bytes[9] {
                0 => false,
                1 => true,
                _ => return Err(Error::Invalid("invalid checkpoint console state".into())),
            },
            bytes: Bytes::from(bytes).slice(10..),
        }),
        Some(&DATA) if bytes.len() >= 9 => Ok(TerminalFrame::Data {
            sequence: u64::from_be_bytes(
                bytes[1..9]
                    .try_into()
                    .map_err(|_| Error::Invalid("invalid terminal sequence".into()))?,
            ),
            bytes: Bytes::from(bytes).slice(9..),
        }),
        Some(&INPUT_ACK) => {
            let value: Value = serde_json::from_slice(&bytes[1..])?;
            let invalid = || Error::Invalid("invalid input acknowledgement".into());
            let flag = |name| value.get(name).and_then(Value::as_bool).ok_or_else(invalid);
            Ok(TerminalFrame::InputAck {
                accepted: flag("accepted")?,
                ended: flag("ended")?,
                shown: flag("shown")?,
                message: serde_json::from_value(
                    value.get("message").cloned().ok_or_else(invalid)?,
                )?,
            })
        }
        Some(&CONTROL) => {
            let value: Value = serde_json::from_slice(&bytes[1..])?;
            match value.get("type").and_then(Value::as_str) {
                Some("resize") => Ok(TerminalFrame::Resize {
                    rows: number(&value, "rows")?,
                    cols: number(&value, "cols")?,
                    cell: terminal::CellPixels {
                        width: number(&value, "cellWidthPixels")?,
                        height: number(&value, "cellHeightPixels")?,
                    },
                    at_sequence: number(&value, "atSequence")?,
                }),
                Some("closed") => Ok(TerminalFrame::Closed {
                    reason: serde_json::from_value(
                        value
                            .get("reason")
                            .cloned()
                            .ok_or_else(|| Error::Invalid("invalid terminal close".into()))?,
                    )?,
                    final_sequence: number(&value, "finalSequence")?,
                }),
                Some(kind) if kind.starts_with("term.") => Ok(TerminalFrame::Answer(value)),
                _ => Err(Error::Invalid("unsupported terminal control".into())),
            }
        }
        _ => Err(Error::Invalid("malformed terminal frame".into())),
    }
}
pub async fn read_shown<R: AsyncRead + Unpin>(
    reader: &mut FrameReader<R>,
) -> Result<crate::video::Shown> {
    let bytes = Bytes::from(read_frame(reader).await?);
    match bytes.first() {
        Some(&stream::viewer::JSON) => Ok(crate::video::Shown::Message(bytes)),
        Some(&stream::viewer::FRAME) => Ok(crate::video::Shown::Frame(bytes)),
        Some(&stream::detail::MESSAGE) => Ok(crate::video::Shown::Detail(bytes)),
        Some(&stream::viewer::SOUND) => Ok(crate::video::Shown::Sound(bytes)),
        Some(&STALE) if bytes.len() == 2 && bytes[1] <= 1 => {
            Ok(crate::video::Shown::Stale(bytes[1] == 1))
        }
        _ => Err(Error::Invalid("malformed video frame".into())),
    }
}
pub(super) async fn write_shown<W: AsyncWrite + Unpin>(
    writer: &mut W,
    shown: &crate::video::Shown,
) -> Result<()> {
    match shown {
        crate::video::Shown::Message(bytes)
        | crate::video::Shown::Frame(bytes)
        | crate::video::Shown::Detail(bytes)
        | crate::video::Shown::Sound(bytes) => write_frame(writer, bytes).await,
        crate::video::Shown::Stale(stale) => write_frame(writer, &[STALE, u8::from(*stale)]).await,
    }
}
pub async fn write_took<W: AsyncWrite + Unpin>(
    writer: &mut W,
    took: crate::video::Took,
) -> Result<()> {
    let byte = match took {
        crate::video::Took::Taken => TAKEN,
        crate::video::Took::Failed => FAILED,
        crate::video::Took::Restart => RESTART,
    };
    write_frame(writer, &[byte]).await
}
pub(super) async fn read_took<R: AsyncRead + Unpin>(
    reader: &mut FrameReader<R>,
) -> Result<crate::video::Took> {
    match read_frame(reader).await?.as_slice() {
        [TAKEN] => Ok(crate::video::Took::Taken),
        [FAILED] => Ok(crate::video::Took::Failed),
        [RESTART] => Ok(crate::video::Took::Restart),
        _ => Err(Error::Invalid("malformed video answer".into())),
    }
}
pub(super) fn number<T: TryFrom<u64>>(value: &Value, key: &str) -> Result<T> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|n| T::try_from(n).ok())
        .ok_or_else(|| Error::Invalid(format!("invalid {key}")))
}
pub async fn write_input<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8]) -> Result<()> {
    if bytes.len() > terminal::TERMINAL_INPUT_MAX_BYTES {
        return Err(Error::Invalid("terminal input exceeds 1 MiB".into()));
    }
    write_parts(writer, &[INPUT], bytes).await
}
pub async fn write_control<W: AsyncWrite + Unpin>(
    writer: &mut W,
    command: &super::CommandEnvelope,
) -> Result<()> {
    write_frame(writer, &control_frame(command)?).await
}
pub async fn write_refresh<W: AsyncWrite + Unpin>(writer: &mut W) -> Result<()> {
    write_frame(writer, &[REFRESH]).await
}
pub async fn write_resize<W: AsyncWrite + Unpin>(
    writer: &mut W,
    cols: u16,
    rows: u16,
) -> Result<()> {
    if cols == 0 || rows == 0 {
        return Err(Error::Invalid("terminal size must be nonzero".into()));
    }
    let mut frame = vec![RESIZE];
    frame.extend(cols.to_be_bytes());
    frame.extend(rows.to_be_bytes());
    write_frame(writer, &frame).await
}
pub(super) async fn read_json<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(
    reader: &mut FrameReader<R>,
) -> Result<T> {
    serde_json::from_slice(&read_frame(reader).await?).map_err(Into::into)
}
pub(super) async fn write_json<W: AsyncWrite + Unpin + Send, T: Serialize + Sync>(
    writer: &mut W,
    value: &T,
) -> Result<()> {
    write_frame(writer, &serde_json::to_vec(value)?).await
}
pub struct FrameReader<R> {
    pub(super) input: R,
    pub(super) prefix: [u8; 4],
    pub(super) prefix_read: usize,
    pub(super) body: Vec<u8>,
    pub(super) body_read: usize,
    pub(super) maximum: usize,
}
impl<R> FrameReader<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            prefix: [0; 4],
            prefix_read: 0,
            body: Vec::new(),
            body_read: 0,
            maximum: MAX_FRAME,
        }
    }
}
pub(super) async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut FrameReader<R>,
) -> Result<Vec<u8>> {
    while reader.prefix_read < 4 {
        let count = reader
            .input
            .read(&mut reader.prefix[reader.prefix_read..])
            .await?;
        if count == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        reader.prefix_read += count;
    }
    if reader.body.is_empty() {
        let size = u32::from_be_bytes(reader.prefix) as usize;
        if size == 0 || size > reader.maximum {
            return Err(Error::Invalid("local frame exceeds its bound".into()));
        }
        reader.body = vec![0; size];
    }
    while reader.body_read < reader.body.len() {
        let count = reader
            .input
            .read(&mut reader.body[reader.body_read..])
            .await?;
        if count == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        reader.body_read += count;
    }
    reader.prefix_read = 0;
    reader.body_read = 0;
    Ok(std::mem::take(&mut reader.body))
}
pub(super) async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8]) -> Result<()> {
    write_parts(writer, &[], bytes).await
}

// Keep the length, terminal header and payload separate. Unix sockets can
// write all three together, and write_all_buf handles partial writes.
async fn write_parts<W: AsyncWrite + Unpin>(
    writer: &mut W,
    header: &[u8],
    payload: &[u8],
) -> Result<()> {
    let length = header.len() + payload.len();
    if length == 0 || length > TERMINAL_FRAME_MAX {
        return Err(Error::Invalid("local frame exceeds its bound".into()));
    }
    let size = u32::try_from(length)
        .map_err(|_| Error::Invalid("local frame length overflow".into()))?
        .to_be_bytes();
    let mut frame = Buf::chain(size.as_slice(), header).chain(payload);
    tokio::time::timeout(WRITE_TIMEOUT, async {
        writer.write_all_buf(&mut frame).await?;
        writer.flush().await
    })
    .await
    .map_err(|_| Error::Other("local client stopped receiving".into()))??;
    Ok(())
}
