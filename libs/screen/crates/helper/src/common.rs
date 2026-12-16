use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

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

#[derive(Clone, Copy, PartialEq)]
enum Known {
    Nothing,
    Where(Option<link::Pointer>),
}

pub(crate) struct Cursor {
    say: mpsc::Sender<Bytes>,
    generation: u64,
    told: Known,
    shapes: link::CursorCache<()>,
}

impl Cursor {
    pub(crate) fn new(say: mpsc::Sender<Bytes>, generation: u64) -> Self {
        Self {
            say,
            generation,
            told: Known::Nothing,
            shapes: link::CursorCache::default(),
        }
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn follow(&mut self, generation: u64) {
        self.generation = generation;
        self.told = Known::Nothing;
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn full(&self) -> bool {
        self.say.capacity() == 0
    }

    pub(crate) fn knows(&self, id: u64) -> bool {
        self.shapes.get(id).is_some()
    }

    // Reserve before encoding an image or taking a pending bitmap. If the link is
    // full, the helper still has the picture to retry before it sends its position.
    pub(crate) fn send_shape(
        &mut self,
        picture: impl FnOnce() -> Option<link::Shape>,
    ) -> Option<()> {
        let room = self.say.try_reserve().ok()?;
        let shape = picture()?;
        let id = shape.id;
        room.send(link::json(&link::FromHelper::Shape { shape }));
        self.shapes.remember(id, ());
        Some(())
    }

    pub(crate) fn is_at(&self, pointer: Option<link::Pointer>) -> bool {
        self.told == Known::Where(pointer)
    }

    pub(crate) fn show(&mut self, pointer: Option<link::Pointer>) {
        if !self.is_at(pointer)
            && let Ok(room) = self.say.try_reserve()
        {
            room.send(link::json(&link::FromHelper::Pointer {
                generation: self.generation,
                pointer,
            }));
            self.told = Known::Where(pointer);
        }
    }
}

struct Pictures<E> {
    generation: u64,
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<E>,
    failed: fn(u64, String) -> E,
    #[cfg(target_os = "linux")]
    redraw: fn() -> E,
}

impl<E: Send + 'static> Output for Pictures<E> {
    fn frame(&self, frame: stream::Encoded) -> bool {
        if frame.is_tile() && self.say.capacity() < 2 {
            return false;
        }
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

pub(crate) struct Frames {
    pub(crate) generation: u64,
    encoding: Mutex<Encoding>,
    #[cfg(target_os = "macos")]
    pub(crate) output: Arc<dyn Output>,
}

pub(crate) struct Encoding {
    pub(crate) encoder: Encoder,
    settings: Settings,
    #[cfg(target_os = "macos")]
    pub(crate) display: Option<objc2_core_foundation::CGRect>,
    #[cfg(target_os = "macos")]
    pub(crate) fresh: bool,
}

impl Frames {
    pub(crate) fn new<E: Send + 'static>(
        generation: u64,
        settings: Settings,
        say: mpsc::Sender<Bytes>,
        events: mpsc::UnboundedSender<E>,
        failed: fn(u64, String) -> E,
        #[cfg(target_os = "linux")] redraw: fn() -> E,
        #[cfg(target_os = "linux")] make: fn(Settings, Arc<dyn Output>) -> Encoder,
    ) -> Arc<Self> {
        let output: Arc<dyn Output> = Arc::new(Pictures {
            generation,
            say,
            events,
            failed,
            #[cfg(target_os = "linux")]
            redraw,
        });
        #[cfg(not(target_os = "linux"))]
        let make = Encoder::new;
        #[cfg(target_os = "macos")]
        let saved = Arc::clone(&output);
        let encoder = make(settings, output);
        Arc::new(Self {
            generation,
            encoding: Mutex::new(Encoding {
                encoder,
                settings,
                #[cfg(target_os = "macos")]
                display: None,
                #[cfg(target_os = "macos")]
                fresh: true,
            }),
            #[cfg(target_os = "macos")]
            output: saved,
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Encoding> {
        self.encoding.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn encode(
        &self,
        picture: stream_encode::Picture<'_>,
        region: Option<stream::Region>,
        changed: f64,
    ) {
        self.lock().encoder.encode(picture, region, changed);
    }

    // A resize reuses the encoder. Compare against the latest live controls,
    // including any rate or pace changes since the last capture request.
    pub(crate) fn configure(&self, update: impl FnOnce(&mut Settings)) {
        let mut current = self.lock();
        let mut next = current.settings;
        update(&mut next);
        if next.format != current.settings.format {
            current.encoder.set_format(next.format);
        }
        if next.bitrate != current.settings.bitrate {
            current.encoder.set_bitrate(next.bitrate);
        }
        if next.pace != current.settings.pace {
            current.encoder.set_pace(next.pace);
        }
        current.settings = next;
    }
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
    fn a_reused_cursor_announces_the_same_position_once_per_capture() {
        let (say, mut read) = mpsc::channel(1);
        let mut cursor = Cursor::new(say, 1);
        let pointer = Some(link::Pointer {
            x: 9.,
            y: 17.,
            shape: 32,
        });
        for generation in 1..=2 {
            cursor.follow(generation);
            cursor.show(pointer);
            assert_eq!(
                read.try_recv().unwrap(),
                link::json(&link::FromHelper::Pointer {
                    generation,
                    pointer
                })
            );
            cursor.show(pointer);
            assert!(read.try_recv().is_err());
        }
    }

    #[test]
    fn a_full_link_neither_consumes_the_cursor_nor_marks_it_sent() {
        let (say, mut read) = mpsc::channel(1);
        let mut cursor = Cursor::new(say.clone(), 7);
        let mut image = Some(link::Shape {
            id: 42,
            png: "cursor".into(),
            x: 1.,
            y: 2.,
            width: 16.,
            height: 16.,
        });
        say.try_send(Bytes::new()).unwrap();
        assert!(cursor.send_shape(|| image.take()).is_none());
        assert!(!cursor.knows(42));
        assert!(read.try_recv().unwrap().is_empty());
        assert!(cursor.send_shape(|| image.take()).is_some());
        assert!(cursor.knows(42));
        assert!(!read.try_recv().unwrap().is_empty());
    }
}
