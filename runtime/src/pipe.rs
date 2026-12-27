//! A line of its own between something that shows and the one who looks at it: a chat, a file, the
//! browser or a screen. It carries whole frames, which an app gets in parts.

#[cfg(feature = "host")]
use std::future::Future;
use std::sync::LazyLock;

use base64::{
    DecodeSliceError, Engine as _,
    engine::{Simd, general_purpose::PAD},
};
use tokio::sync::mpsc;

/// What a pipe can show beside a file, which goes by its path.
pub const CHAT_PIPE: &str = "chat";
pub(crate) const BROWSER_PIPE: &str = "browser";
pub(crate) const CODE_PIPE: &str = "code";
pub(crate) const SCREEN_PIPE: &str = "screen";
pub(crate) const WINDOW_PIPE: &str = "desktop-window";
/// What people draw together on a thing of the canvas. The key of the thing comes after it.
#[cfg(feature = "host")]
pub(crate) const SHEET_PIPE: &str = "sheet:";
pub(crate) const PIPE_QUEUE: usize = 64;
pub const MOST_PIPE_FRAME: usize = 64 * 1024 * 1024;
pub(crate) const PART_BYTES: usize = 256 * 1024;
pub(crate) const ENCODED_PART_BYTES: usize = PART_BYTES.div_ceil(3) * 4;
pub(crate) static BASE64: LazyLock<Simd> = LazyLock::new(|| Simd::standard(PAD));

pub(crate) fn shows_video(key: &str) -> bool {
    matches!(key, BROWSER_PIPE | SCREEN_PIPE | WINDOW_PIPE)
}

#[derive(Debug)]
pub struct PipeEnds {
    pub sender: mpsc::Sender<Vec<u8>>,
    pub receiver: mpsc::Receiver<Vec<u8>>,
}

pub(crate) fn append_part(
    data: &str,
    bytes: &mut Vec<u8>,
    limit: usize,
) -> Result<(), DecodeSliceError> {
    let start = bytes.len();
    if data.len() > ENCODED_PART_BYTES || start > limit {
        return Err(DecodeSliceError::OutputSliceTooSmall);
    }
    let space = base64::decoded_len_estimate(data.len())
        .min(PART_BYTES)
        .min(limit - start);
    bytes.resize(start + space, 0);
    let decoded = BASE64.decode_slice(data, &mut bytes[start..]);
    bytes.truncate(start + decoded.as_ref().copied().unwrap_or_default());
    decoded.map(|_| ())
}

/// Few messages wait here for a slow viewer. Pictures would be old by then, and a document keeps the rest itself.
#[cfg(feature = "host")]
const WAITING: usize = 4;

#[cfg(feature = "host")]
pub(crate) trait Viewed: Send + 'static {
    fn send(&self, message: Vec<u8>) -> impl Future<Output = bool> + Send;
    fn receive(&mut self) -> impl Future<Output = Option<Vec<u8>>> + Send;
}

#[cfg(feature = "host")]
pub(crate) fn carry<V: Viewed>(mut viewed: V) -> PipeEnds {
    let (sender, mut from_view) = mpsc::channel(PIPE_QUEUE);
    let (to_view, receiver) = mpsc::channel(WAITING);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                message = from_view.recv() => {
                    let Some(message) = message else { break };
                    if !viewed.send(message).await {
                        break;
                    }
                }
                reply = async {
                    let room = to_view.reserve().await.ok()?;
                    Some((room, viewed.receive().await))
                }, if !to_view.is_closed() => {
                    if let Some((room, message)) = reply {
                        let Some(message) = message else { break };
                        room.send(message);
                    }
                }
            }
        }
    });
    PipeEnds { sender, receiver }
}
