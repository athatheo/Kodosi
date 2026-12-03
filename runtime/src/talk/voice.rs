use std::{
    cell::Cell,
    path::Path,
    sync::{
        Arc, Once,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use super::cue::Cue;
use ptts::{
    checkpoint::{Checkpoint, ResolveOptions},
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
pub(super) const LINE: u64 = 0;

struct Order {
    wave: u64,
    sentence: u64,
    say: Say,
}

enum Say {
    Text(String),
    Sound(Vec<f32>),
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
        #[expect(
            clippy::cast_precision_loss,
            reason = "a piece has a few hundred samples"
        )]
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
        let Some((samples, work)) = rest.filter(|(samples, _)| *samples >= ENOUGH) else {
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
    #[expect(
        clippy::cast_precision_loss,
        reason = "a sentence has less than a million samples"
    )]
    Duration::from_secs_f32(samples as f32 / RATE as f32)
}

pub(super) struct Voice {
    orders: mpsc::Sender<Order>,
    wave: Arc<AtomicU64>,
    speaker: Speaker,
}

impl Voice {
    pub(super) fn start(
        models: &Path,
        speaker: Speaker,
        failed: impl Fn(Option<u64>, String) + Send + 'static,
    ) -> Self {
        let (orders, waiting) = mpsc::channel::<Order>();
        let wave = Arc::new(AtomicU64::new(0));
        let models = models.to_owned();
        let thread = std::thread::Builder::new()
            .name("kodosi-voice".to_owned())
            .spawn({
                let (wave, speaker) = (Arc::clone(&wave), Arc::clone(&speaker));
                move || {
                    if let Err(error) = speak(&models, &waiting, &wave, &speaker, &failed) {
                        failed(None, error.to_string());
                    }
                }
            });
        if let Err(error) = thread {
            tracing::warn!(%error, "the voice of a talk got no thread");
        }
        Self {
            orders,
            wave,
            speaker,
        }
    }

    pub(super) fn say(&self, sentence: u64, text: String) {
        self.order(sentence, Say::Text(text));
    }

    pub(super) fn cue(&self, cue: Cue) {
        self.order(CUE, Say::Sound(cue.sound()));
    }

    fn order(&self, sentence: u64, say: Say) {
        let wave = self.wave.load(Ordering::Acquire);
        drop(self.orders.send(Order {
            wave,
            sentence,
            say,
        }));
    }

    pub(super) fn hush(&self) {
        let wave = self.wave.fetch_add(1, Ordering::AcqRel) + 1;
        (self.speaker)(wave, Sound::Hush);
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.wave.fetch_add(1, Ordering::AcqRel);
    }
}

fn speak(
    models: &Path,
    waiting: &mpsc::Receiver<Order>,
    wave: &AtomicU64,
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
    let mut voice = checkpoint
        .builder(Lang::En)
        .device(DeviceKind::Cpu)
        .build()?;
    checkpoint.register_voices(&mut voice);
    let session = voice.session_default(&SpeechOptions::default())?;
    let mut pace = Pace::default();
    while let Ok(order) = waiting.recv() {
        let current = || wave.load(Ordering::Acquire) == order.wave;
        if !current() {
            continue;
        }
        let started = Cell::new(false);
        let play = |samples: &[f32]| {
            if !samples.is_empty() {
                let sentence = order.sentence;
                started.set(true);
                speaker(order.wave, Sound::Part { sentence, samples });
            }
        };
        let end = || {
            speaker(
                order.wave,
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
        match said {
            Ok(true) => end(),
            Ok(false) => {}
            Err(error) => {
                // The app waits for the end of each sentence whose sound it started to play.
                if started.get() {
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
    fn the_silence_around_a_sentence_is_left_out_and_its_pauses_stay() {
        let quiet = |pieces: usize| vec![0.0005_f32; pieces * PIECE];
        let voice = |pieces: usize| vec![0.1_f32; pieces * PIECE];
        let sound = [quiet(15), voice(50), quiet(12), voice(30), quiet(75)].concat();

        let mut trim = Trim::default();
        let mut heard = Vec::new();
        for part in sound.chunks(1_000) {
            heard.extend(trim.take(part));
        }
        heard.extend(trim.end());

        assert_eq!(heard.len(), LEAD + (50 + 12 + 30) * PIECE + PAUSE);
        assert_eq!(heard[LEAD - 1], 0.0005);
        assert_eq!(heard[LEAD], 0.1);

        let mut silence = Trim::default();
        assert_eq!(silence.take(&quiet(40)), Vec::<f32>::new());
        assert_eq!(silence.end(), Vec::<f32>::new());
    }

    #[test]
    fn a_voice_that_makes_sound_about_as_slowly_as_it_plays_is_slow_until_it_is_fast_again() {
        let second = RATE as usize;
        let millis = Duration::from_millis;
        let mut pace = Pace::default();
        pace.made(3 * second, millis(900), Some((2 * second, millis(600))));
        assert!(!pace.slow);
        pace.made(3 * second, millis(2_900), Some((2 * second, millis(1_900))));
        assert!(pace.slow);
        pace.made(second / 2, millis(900), Some((second / 4, millis(10))));
        assert!(pace.slow);
        pace.made(2 * second, millis(700), Some((second, millis(300))));
        assert!(!pace.slow);
    }
}
