use std::{
    cell::Cell,
    collections::VecDeque,
    path::Path,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, Once, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use super::cue::Cue;
use ptts::{
    checkpoint::{Checkpoint, ResolveOptions},
    loader::DEFAULT_VOICE_FILE,
    preprocess::Lang,
    synth::{DeviceKind, Quant, SpeechOptions},
};

pub const RATE: u32 = 24_000;
const HELPERS: usize = 1;
/// Phonon puts about 0.15 s of silence before each sentence and 0.75 s after it.
const SILENCE: f32 = 0.003;
const PIECE: usize = RATE as usize / 100;
const LEAD: usize = 3 * PIECE;
const PAUSE: usize = 25 * PIECE;
const SLOW: f32 = 0.8;
const ENOUGH: usize = RATE as usize / 2;
/// Phonon makes the start of a sentence at an uneven pace, so with less sound ahead a short stop of
/// the voice stops the first word.
const AHEAD: usize = RATE as usize / 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sound<'a> {
    Part { sentence: u64, samples: &'a [f32] },
    End { sentence: u64 },
    Hush,
}

/// Called from the voice's thread and from the runtime's, never at the same time for one wave.
pub type Speaker = Arc<dyn Fn(u64, Sound<'_>) + Send + Sync>;

pub(super) const CUE: u64 = u64::MAX;
pub(super) const END_CUE: u64 = u64::MAX - 1;
pub(super) const LINE: u64 = 0;

struct Order {
    wave: u64,
    sentence: u64,
    say: Say,
}

enum Say {
    Text(String),
    Sound(&'static [f32]),
}

#[derive(Default)]
struct Trim {
    started: bool,
    quiet: Vec<f32>,
    rest: Vec<f32>,
}

impl Trim {
    fn take(&mut self, samples: &[f32]) -> Vec<f32> {
        self.rest.extend_from_slice(samples);
        let whole = self.rest.len() - self.rest.len() % PIECE;
        let rest = self.rest.split_off(whole);
        let pieces = std::mem::replace(&mut self.rest, rest);
        let mut ready = Vec::new();
        for piece in pieces.chunks(PIECE) {
            self.piece(piece, &mut ready);
        }
        ready
    }

    fn end(mut self) -> Vec<f32> {
        let mut ready = Vec::new();
        let rest = std::mem::take(&mut self.rest);
        if !rest.is_empty() {
            self.piece(&rest, &mut ready);
        }
        if self.started {
            ready.extend_from_slice(&self.quiet[..self.quiet.len().min(PAUSE)]);
        }
        ready
    }

    fn piece(&mut self, piece: &[f32], ready: &mut Vec<f32>) {
        let power = piece.iter().map(|sample| sample * sample).sum::<f32>();
        let loud = (power / piece.len() as f32).sqrt() >= SILENCE;
        if !loud {
            self.quiet.extend_from_slice(piece);
            return;
        }
        let kept = if self.started {
            0
        } else {
            self.quiet.len().saturating_sub(LEAD)
        };
        ready.extend_from_slice(&self.quiet[kept..]);
        ready.extend_from_slice(piece);
        self.quiet.clear();
        self.started = true;
    }
}

#[derive(Default)]
struct Pace {
    sound: Duration,
    work: Duration,
    slow: bool,
}

impl Pace {
    fn made(&mut self, samples: usize, work: Duration, rest: Option<(usize, Duration)>) {
        self.sound += length(samples);
        self.work += work;
        let Some((samples, work)) = rest
            .filter(|(samples, _)| *samples >= ENOUGH)
            .or_else(|| (self.slow && samples >= ENOUGH).then_some((samples, work)))
        else {
            return;
        };
        let sound = length(samples);
        let slow = work.as_secs_f32() > SLOW * sound.as_secs_f32();
        if slow && !self.slow {
            tracing::warn!(
                sound_ms = sound.as_millis(),
                work_ms = work.as_millis(),
                "the voice of a talk makes its sound too slowly to play it part by part"
            );
        }
        self.slow = slow;
    }
}

fn length(samples: usize) -> Duration {
    Duration::from_secs_f32(samples as f32 / RATE as f32)
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Order>,
    active: Option<u64>,
    playback: u64,
    speech: Option<u64>,
    pulse: Option<u64>,
    closed: bool,
}

impl Queue {
    fn hush(&mut self) -> u64 {
        self.pulse = None;
        self.speech = None;
        self.playback += 1;
        self.playback
    }
}

#[derive(Default)]
struct Orders {
    // Always lock `emit` before `queue` so speaker callbacks stay ordered with wave bumps.
    emit: Mutex<()>,
    queue: Mutex<Queue>,
    ready: Condvar,
    wave: AtomicU64,
}

impl Orders {
    fn emit(&self) -> MutexGuard<'_, ()> {
        self.emit.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> Option<Order> {
        let mut queue = self.lock();
        queue.active = None;
        while queue.pending.is_empty() && !queue.closed {
            queue = self
                .ready
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let order = queue.pending.pop_front()?;
        queue.active = Some(order.wave);
        Some(order)
    }

    fn clear(&self, close: bool) -> u64 {
        let mut queue = self.lock();
        queue.pending.clear();
        queue.closed = close;
        if close {
            self.ready.notify_one();
        }
        self.wave.fetch_add(1, Ordering::AcqRel);
        queue.hush()
    }

    fn begin(&self, order: &Order) -> Option<(u64, bool)> {
        let mut queue = self.lock();
        if order.wave != self.wave.load(Ordering::Acquire) {
            return None;
        }
        let interrupt = queue.pulse.is_some();
        if interrupt {
            queue.hush();
        }
        queue.speech = Some(order.sentence);
        Some((queue.playback, interrupt))
    }
}

pub(super) struct Voice {
    orders: Arc<Orders>,
    speaker: Speaker,
}

impl Voice {
    pub(super) fn start(
        models: &Path,
        speaker: Speaker,
        failed: impl Fn(Option<u64>, String) + Send + Sync + 'static,
    ) -> Self {
        let orders = Arc::new(Orders::default());
        let models = models.to_owned();
        let failed = Arc::new(failed);
        let thread = std::thread::Builder::new()
            .name("kodosi-voice".to_owned())
            .spawn({
                let (orders, speaker, failed) = (
                    Arc::clone(&orders),
                    Arc::clone(&speaker),
                    Arc::clone(&failed),
                );
                move || {
                    if let Err(error) = speak(&models, &orders, &speaker, &*failed) {
                        failed(None, error.to_string());
                    }
                }
            });
        if let Err(error) = thread {
            failed(None, error.to_string());
        }
        Self { orders, speaker }
    }

    pub(super) fn say(&self, sentence: u64, text: String) {
        self.order(sentence, Say::Text(text));
    }

    pub(super) fn cue(&self, cue: Cue) {
        let sentence = if cue == Cue::Ended { END_CUE } else { CUE };
        self.order(sentence, Say::Sound(cue.sound()));
    }

    pub(super) fn pulse(&self, sentence: u64) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        if queue.speech.is_some() || queue.pulse.is_some() {
            return;
        }
        queue.pulse = Some(sentence);
        let wave = queue.playback;
        drop(queue);
        let samples = Cue::Working.sound();
        (self.speaker)(wave, Sound::Part { sentence, samples });
        (self.speaker)(wave, Sound::End { sentence });
    }

    pub(super) fn stop_pulse(&self, sentence: u64) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        if queue.pulse == Some(sentence) {
            let wave = queue.hush();
            drop(queue);
            (self.speaker)(wave, Sound::Hush);
        }
    }

    pub(super) fn played(&self, sentence: u64) {
        let mut queue = self.orders.lock();
        queue.speech.take_if(|id| *id == sentence);
        queue.pulse.take_if(|id| *id == sentence);
    }

    fn order(&self, sentence: u64, say: Say) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        let wave = self.orders.wave.load(Ordering::Acquire);
        // A cue needs no speech model. Keep it behind earlier speech, such as a farewell.
        if let Say::Sound(samples) = say
            && queue.active != Some(wave)
            && queue.pending.is_empty()
        {
            let wave = queue.playback;
            drop(queue);
            (self.speaker)(wave, Sound::Part { sentence, samples });
            (self.speaker)(wave, Sound::End { sentence });
            return;
        }
        queue.pending.push_back(Order {
            wave,
            sentence,
            say,
        });
        self.orders.ready.notify_one();
    }

    pub(super) fn hush(&self) {
        let _emit = self.orders.emit();
        (self.speaker)(self.orders.clear(false), Sound::Hush);
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.orders.clear(true);
    }
}

fn speak(
    models: &Path,
    orders: &Orders,
    speaker: &Speaker,
    failed: &impl Fn(Option<u64>, String),
) -> ptts::Result<()> {
    static THREADS: Once = Once::new();
    // By default xn starts a thread for each core and keeps each one busy while it waits.
    THREADS.call_once(|| {
        xn::threadpool::start_pool_with(
            xn::threadpool::PoolConfig {
                workers: HELPERS,
                spin_budget: Some(0),
            },
            |work| {
                let helper = std::thread::Builder::new()
                    .name("kodosi-voice-helper".to_owned())
                    .spawn(work);
                if let Err(error) = helper {
                    tracing::warn!(%error, "the voice of a talk got no helper thread");
                }
            },
        );
    });
    let checkpoint = Checkpoint::resolve(
        models,
        ResolveOptions {
            quant: Quant::Q80,
            weights: None,
        },
    )?;
    // Require the bundled embedding. Optional registration can silently change Dosi's voice.
    let voice = checkpoint
        .builder(Lang::En)
        .device(DeviceKind::Cpu)
        .add_voice("default", models.join(DEFAULT_VOICE_FILE))
        .build()?;
    let session = voice.session_default(&SpeechOptions::default())?;
    let mut pace = Pace::default();
    while let Some(order) = orders.next() {
        let current = || orders.wave.load(Ordering::Acquire) == order.wave;
        if !current() {
            continue;
        }
        let started = Cell::new(None);
        let play = |samples: &[f32]| {
            if !samples.is_empty() {
                let _emit = orders.emit();
                if !current() {
                    return;
                }
                let sentence = order.sentence;
                let wave = if let Some(wave) = started.get() {
                    wave
                } else {
                    let Some((wave, interrupt)) = orders.begin(&order) else {
                        return;
                    };
                    if interrupt {
                        speaker(wave, Sound::Hush);
                    }
                    started.set(Some(wave));
                    wave
                };
                speaker(wave, Sound::Part { sentence, samples });
            }
        };
        let end = || {
            let _emit = orders.emit();
            let wave = match started.get() {
                Some(wave) => {
                    if !current() {
                        return;
                    }
                    wave
                }
                None => {
                    let queue = orders.lock();
                    if order.wave != orders.wave.load(Ordering::Acquire) {
                        return;
                    }
                    queue.playback
                }
            };
            speaker(
                wave,
                Sound::End {
                    sentence: order.sentence,
                },
            );
        };
        let said = match &order.say {
            Say::Sound(samples) => {
                play(samples);
                Ok(true)
            }
            Say::Text(text) => session.stream(text).and_then(|stream| {
                let began = Instant::now();
                let mut trim = Trim::default();
                let mut held = Some(Vec::new());
                let mut made = 0;
                let mut first = None;
                for part in stream {
                    let samples = part?;
                    if !current() {
                        return Ok(false);
                    }
                    made += samples.len();
                    first.get_or_insert_with(|| (Instant::now(), made));
                    let ready = trim.take(&samples);
                    let Some(sound) = held.as_mut() else {
                        play(&ready);
                        continue;
                    };
                    sound.extend(ready);
                    if !pace.slow && sound.len() >= AHEAD {
                        play(sound);
                        held = None;
                    }
                }
                let rest = trim.end();
                match held {
                    Some(mut sound) => {
                        sound.extend(rest);
                        play(&sound);
                    }
                    None => play(&rest),
                }
                let rest = first.map(|(at, had)| (made - had, at.elapsed()));
                pace.made(made, began.elapsed(), rest);
                Ok(true)
            }),
        };
        if !current() {
            continue;
        }
        match said {
            Ok(true) => end(),
            Ok(false) => {}
            Err(error) => {
                // The app waits for the end of each sentence whose sound it started to play.
                if started.get().is_some() {
                    end();
                }
                failed(Some(order.sentence), error.to_string());
            }
        }
    }
    tracing::info!(
        sound_ms = pace.sound.as_millis(),
        work_ms = pace.work.as_millis(),
        "the voice of a talk with Dosi made its sound"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_can_play_during_synthesis_without_cancelling_or_overtaking_speech() {
        let played = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::clone(&played);
        let voice = Voice {
            orders: Arc::default(),
            speaker: Arc::new(move |wave, event| {
                if let Sound::Part { sentence, .. } = event {
                    output.lock().unwrap().push((wave, sentence));
                }
            }),
        };
        voice.say(1, "First.".into());
        voice.say(2, "Second.".into());
        let first = voice.orders.next().unwrap();
        voice.pulse(3);
        voice.played(3);
        voice.pulse(4);
        assert_eq!(voice.orders.begin(&first), Some((1, true)));
        voice.stop_pulse(4);
        voice.pulse(5);
        assert_eq!(*played.lock().unwrap(), [(0, 3), (0, 4)]);
        let second = voice.orders.next().unwrap();
        assert_eq!(voice.orders.begin(&second), Some((1, false)));
        voice.hush();
        assert!(voice.orders.begin(&second).is_none());
    }

    #[test]
    fn cues_bypass_cold_synthesis_but_respect_farewells_and_interruptions() {
        let sounds = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&sounds);
        let voice = Voice {
            orders: Arc::default(),
            speaker: Arc::new(move |wave, sound| {
                let event = match sound {
                    Sound::Part { samples, .. } => {
                        assert!(samples.iter().any(|s| s.abs() > 0.01));
                        "audio"
                    }
                    Sound::End { .. } => "end",
                    Sound::Hush => "hush",
                };
                heard.lock().unwrap().push((wave, event));
            }),
        };
        voice.cue(Cue::Ready);
        voice.say(1, "First.".into());
        voice.say(2, "No longer relevant.".into());
        voice.hush();
        voice.cue(Cue::Heard);
        voice.say(LINE, "Goodbye.".into());
        voice.cue(Cue::Ended);
        assert_eq!(
            *sounds.lock().unwrap(),
            [
                (0, "audio"),
                (0, "end"),
                (1, "hush"),
                (1, "audio"),
                (1, "end"),
            ]
        );
        let orders = Arc::clone(&voice.orders);
        let pending = || {
            orders
                .queue
                .lock()
                .unwrap()
                .pending
                .iter()
                .map(|order| order.sentence)
                .collect::<Vec<_>>()
        };
        assert_eq!(pending(), [LINE, END_CUE]);
        drop(voice);
        assert!(pending().is_empty());
    }
}
