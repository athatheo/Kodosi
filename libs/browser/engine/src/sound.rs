use std::{
    cell::Cell,
    os::raw::c_int,
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use cef::*;
use shared_browser::link::EncodedSound;
use stream::sound::{Encoder, FRAMES, RATE, SAMPLES};
use tokio::sync::mpsc;

#[derive(Default)]
pub(crate) struct Output {
    selection: Cell<u32>,
    route: Arc<Mutex<Option<Route>>>,
}

struct Route {
    tab: i64,
    number: u32,
    sender: mpsc::Sender<Chunk>,
    run: Arc<Run>,
}

// Only the browser link thread touches the encoder. A selection change
// invalidates queued PCM without waiting for encoding or a socket write.
struct Run {
    window: i64,
    stream: u32,
    encoder: Mutex<Option<Box<Encoder>>>,
}

pub(crate) struct Chunk {
    run: Weak<Run>,
    captured: Instant,
    number: u32,
    samples: [f32; SAMPLES],
}

impl Chunk {
    pub(crate) fn encode(self) -> Option<Vec<u8>> {
        if self.captured.elapsed() > Duration::from_millis(40) {
            return None;
        }
        let run = self.run.upgrade()?;
        let mut encoder = run.encoder.lock().ok()?;
        if encoder.is_none() {
            *encoder = Some(Box::new(Encoder::new()?));
        }
        let packet = encoder
            .as_mut()?
            .encode(run.stream, self.number, &self.samples)?;
        Some(
            EncodedSound {
                window: run.window,
                packet,
            }
            .to_message(),
        )
    }
}

impl Output {
    pub(crate) fn selection(&self) -> u32 {
        self.selection.get()
    }

    pub(crate) fn retire(&self) {
        self.selection
            .set(self.selection.get().wrapping_add(1).max(1));
        self.route
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    pub(crate) fn listen(
        &self,
        window: i64,
        tab: i64,
        selection: u32,
        stream: Option<u32>,
        sender: &mpsc::Sender<Chunk>,
    ) {
        if selection != self.selection() {
            return;
        }
        let mut current = self.route.lock().unwrap_or_else(PoisonError::into_inner);
        if current.as_ref().map(|route| route.run.stream) != stream {
            *current = stream.map(|stream| Route {
                tab,
                number: 0,
                sender: sender.clone(),
                run: Arc::new(Run {
                    window,
                    stream,
                    encoder: Mutex::default(),
                }),
            });
        }
    }

    // CEF asks once when playback becomes audible. A viewer may turn sound
    // on later, or already be listening while the display is being replaced.
    // The packet callback still needs a live route before it reads samples.
    pub(crate) fn prepare(&self, tab: i64, displayed: bool) -> bool {
        displayed
            || self
                .route
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_some_and(|route| route.tab == tab)
    }

    pub(crate) fn handler(&self) -> AudioHandler {
        Capture::new(self.route.clone(), Arc::default())
    }
}

fn sample(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-1., 1.)
    } else {
        0.
    }
}

wrap_audio_handler! {
    struct Capture {
        route: Arc<Mutex<Option<Route>>>,
        stereo: Arc<AtomicBool>,
    }

    impl AudioHandler {
        fn audio_parameters(&self, browser: Option<&mut Browser>, params: Option<&mut AudioParameters>) -> c_int {
            let Some(params) = params else { return 0 };
            let Some(id) = browser.map(|b| i64::from(b.identifier())) else { return 0 };
            if !crate::engine::with(|engine| engine.prepare_sound(id)).unwrap_or(false) {
                return 0;
            }
            params.sample_rate = RATE as c_int;
            params.frames_per_buffer = FRAMES as c_int;
            params.channel_layout = ChannelLayout::LAYOUT_STEREO;
            1
        }

        fn on_audio_stream_started(&self, _browser: Option<&mut Browser>, params: Option<&AudioParameters>, channels: c_int) {
            let stereo = channels == 2 && params.is_some_and(|p| p.sample_rate == RATE as c_int && p.frames_per_buffer == FRAMES as c_int);
            self.stereo.store(stereo, Ordering::Release);
        }

        fn on_audio_stream_packet(&self, browser: Option<&mut Browser>, data: *mut *const f32, frames: c_int, _pts: i64) {
            if data.is_null() || frames != FRAMES as c_int || !self.stereo.load(Ordering::Acquire) {
                return;
            }
            let Ok(mut guard) = self.route.try_lock() else { return };
            let Some(route) = guard.as_mut() else { return };
            if !browser.is_some_and(|b| i64::from(b.identifier()) == route.tab) {
                return;
            }
            let number = route.number;
            route.number = number.wrapping_add(1);
            let Ok(slot) = route.sender.try_reserve() else { return };
            // SAFETY: CEF provides one plane per channel for the duration of
            // this callback. The matching stream start confirmed two channels.
            let (left, right) = unsafe { (*data, *data.add(1)) };
            if left.is_null() || right.is_null() {
                return;
            }
            // SAFETY: Both non-null planes contain exactly frames samples.
            let (left, right) = unsafe {
                (std::slice::from_raw_parts(left, FRAMES), std::slice::from_raw_parts(right, FRAMES))
            };
            let mut samples = [0.; SAMPLES];
            for (frame, (&l, &r)) in samples.chunks_exact_mut(2).zip(left.iter().zip(right)) {
                frame.copy_from_slice(&[sample(l), sample(r)]);
            }
            slot.send(Chunk { run: Arc::downgrade(&route.run), captured: Instant::now(), number, samples });
        }

        fn on_audio_stream_stopped(&self, _browser: Option<&mut Browser>) {
            self.stereo.store(false, Ordering::Release);
        }

        fn on_audio_stream_error(&self, _browser: Option<&mut Browser>, _problem: Option<&CefString>) {
            self.stereo.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preparing_a_visible_tab_never_subscribes_or_revives_a_listener() {
        let sound = Output::default();
        let (sender, _receiver) = mpsc::channel(1);
        sound.retire();
        let visit = sound.selection();

        assert!(sound.prepare(1, true));
        assert!(!sound.prepare(1, false));
        sound.listen(7, 1, visit, Some(8), &sender);
        assert!(sound.prepare(1, false));
        assert!(!sound.prepare(2, false));
        sound.listen(7, 1, visit, None, &sender);
        assert!(!sound.prepare(1, false));

        sound.retire();
        sound.listen(7, 2, visit, Some(9), &sender);
        assert!(sound.prepare(2, true));
        assert!(!sound.prepare(2, false));
    }
}
