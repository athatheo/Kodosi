use std::hash::{DefaultHasher, Hash, Hasher};

use bytes::Bytes;
use screen::link::{self, Message, ToHelper};
use stream::viewer::{Input, KeyAction, MouseAction};
use stream_encode::{Encoder, Output, Settings};
use tokio::{io::AsyncWriteExt as _, sync::mpsc};

// JSON clients that read numbers as doubles must agree on the exact identifier.
pub(crate) fn shape_id(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish() & ((1 << 53) - 1)
}

// Reserve before encoding a Mac image or taking a pending bitmap. If the link is
// full, the helper still has the picture to retry before it sends its position.
pub(crate) fn send_shape(
    say: &mpsc::Sender<Bytes>,
    known: &mut link::CursorCache<()>,
    picture: impl FnOnce() -> Option<link::Shape>,
) -> Option<()> {
    let room = say.try_reserve().ok()?;
    let shape = picture()?;
    let id = shape.id;
    room.send(link::json(&link::FromHelper::Shape { shape }));
    known.remember(id, ());
    Some(())
}

pub(crate) struct Pictures<E> {
    pub generation: u64,
    pub say: mpsc::Sender<Bytes>,
    pub events: mpsc::UnboundedSender<E>,
    pub failed: fn(u64, String) -> E,
    #[cfg(target_os = "linux")]
    pub redraw: fn() -> E,
}

impl<E: Send + 'static> Output for Pictures<E> {
    fn frame(&self, frame: stream::Encoded) -> bool {
        // Do not allocate and copy a full frame when the pipe is full.
        let Ok(room) = self.say.try_reserve() else {
            return false;
        };
        room.send(link::frame(self.generation, &frame));
        true
    }

    fn failed(&self, problem: String) {
        drop(self.events.send((self.failed)(self.generation, problem)));
    }

    #[cfg(target_os = "linux")]
    fn redraw(&self) {
        drop(self.events.send((self.redraw)()));
    }
}

pub(crate) fn apply_settings(encoder: &mut Encoder, previous: &mut Settings, next: Settings) {
    if next.format != previous.format {
        encoder.set_format(next.format);
    }
    if next.bitrate != previous.bitrate {
        encoder.set_bitrate(next.bitrate);
    }
    if next.pace != previous.pace {
        encoder.set_pace(next.pace);
    }
    *previous = next;
}

pub(crate) const fn lets_go(input: &Input) -> bool {
    matches!(
        input,
        Input::Mouse {
            action: MouseAction::Release,
            ..
        } | Input::Key {
            action: KeyAction::Up,
            ..
        }
    )
}

pub(crate) fn is_modifier(code: &str) -> bool {
    matches!(
        code,
        "ShiftLeft"
            | "ShiftRight"
            | "ControlLeft"
            | "ControlRight"
            | "AltLeft"
            | "AltRight"
            | "MetaLeft"
            | "MetaRight"
            | "CapsLock"
            | "Fn"
    )
}

pub(crate) fn single(text: &str) -> Option<char> {
    let mut characters = text.chars();
    characters.next().filter(|_| characters.next().is_none())
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) fn typed(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) fn png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}

pub(crate) async fn write(mut saying: mpsc::Receiver<Bytes>) {
    let mut output = tokio::io::stdout();
    while let Some(message) = saying.recv().await {
        if output.write_all(&message).await.is_err() || output.flush().await.is_err() {
            return;
        }
    }
}

pub(crate) async fn read(heard: mpsc::Sender<ToHelper>) {
    let mut input = tokio::io::stdin();
    while let Ok(Some(message)) = link::read::<ToHelper>(&mut input).await {
        if let Message::Said(said) = message
            && heard.send(said).await.is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_link_neither_consumes_the_cursor_nor_marks_it_sent() {
        let (say, mut read) = mpsc::channel(1);
        let mut known = link::CursorCache::default();
        let mut image = Some(link::Shape {
            id: 42,
            png: "cursor".into(),
            x: 1.,
            y: 2.,
            width: 16.,
            height: 16.,
        });
        say.try_send(Bytes::new()).unwrap();
        assert!(send_shape(&say, &mut known, || image.take()).is_none());
        assert!(known.get(42).is_none());
        assert!(read.try_recv().unwrap().is_empty());
        assert!(send_shape(&say, &mut known, || image.take()).is_some());
        assert!(known.get(42).is_some());
        assert!(!read.try_recv().unwrap().is_empty());
    }
}
