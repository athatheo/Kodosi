use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use tokio::sync::mpsc;
use tract_onnx::prelude::*;

use super::mel::{self, Mel};

const VOICE_MODEL: &str = "silero_vad_16k_op15.onnx";
const TURN_MODEL: &str = "smart-turn-v3.2-gpu.onnx";

const CHUNK: usize = 512;
const CONTEXT: usize = 64;
const MEMORY: usize = 128;
const VOICE: f32 = 0.5;
const NO_VOICE: f32 = 0.35;
const CHUNKS_TO_START: u32 = 4;
const CHUNKS_TO_STOP: u32 = 7;
pub(super) const STOPS_AFTER: Duration =
    Duration::from_millis(CHUNKS_TO_STOP as u64 * CHUNK as u64 * 1_000 / mel::RATE as u64);
const CHUNKS_TO_JUDGE: u32 = 22;
const LEAD: usize = mel::RATE / 5 + CHUNKS_TO_START as usize * CHUNK;
const FINISHED: f32 = 0.5;
const WAITING: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Heard {
    Ready,
    Voice(bool),
    Finished(bool),
    Failed(String),
}

struct Sound {
    new_words: bool,
    samples: Vec<f32>,
}

#[derive(Clone)]
pub(crate) struct Microphone {
    sound: mpsc::Sender<Sound>,
    new_words: Arc<AtomicBool>,
    stream: Option<super::cloud::Mic>,
}

impl Microphone {
    pub(crate) fn hear(&self, samples: &[f32]) {
        if let Some(stream) = &self.stream
            && !samples.is_empty()
        {
            stream.send(samples);
        }
        let Ok(slot) = self.sound.try_reserve() else {
            return;
        };
        slot.send(Sound {
            new_words: self.new_words.swap(false, Ordering::AcqRel),
            samples: samples.to_vec(),
        });
    }
}

pub(super) struct Ears {
    microphone: Microphone,
}

impl Ears {
    fn channel() -> (Self, mpsc::Receiver<Sound>) {
        let (sound, waiting) = mpsc::channel(WAITING);
        let microphone = Microphone {
            sound,
            new_words: Arc::default(),
            stream: None,
        };
        (Self { microphone }, waiting)
    }

    pub(super) fn start(models: &Path, heard: impl Fn(Heard) + Send + Sync + 'static) -> Self {
        Self::start_with(models, None, heard)
    }

    pub(super) fn start_with(
        models: &Path,
        stream: Option<super::cloud::Mic>,
        heard: impl Fn(Heard) + Send + Sync + 'static,
    ) -> Self {
        let (mut ears, mut waiting) = Self::channel();
        let judge = stream.is_none();
        ears.microphone.stream = stream;
        let models = models.to_owned();
        let heard: Arc<dyn Fn(Heard) + Send + Sync> = Arc::new(heard);
        let thread = std::thread::Builder::new()
            .name("kodosi-ears".to_owned())
            .spawn({
                let heard = Arc::clone(&heard);
                move || {
                    if let Err(error) = listen(&models, &mut waiting, &heard, judge) {
                        heard(Heard::Failed(format!("{error:#}")));
                    }
                }
            });
        if let Err(error) = thread {
            heard(Heard::Failed(error.to_string()));
        }
        ears
    }

    pub(super) fn microphone(&self) -> Microphone {
        self.microphone.clone()
    }

    pub(super) fn new_words(&self) {
        self.microphone.new_words.store(true, Ordering::Release);
        self.microphone.hear(&[]);
    }
}

type Model = Arc<TypedRunnableModel>;

fn load(models: &Path, judge: bool) -> TractResult<(Model, Option<Model>)> {
    let file = |name: &str| -> PathBuf { models.join(name) };
    let voice = onnx()
        .model_for_path(file(VOICE_MODEL))?
        .with_input_fact(0, f32::fact([1, CONTEXT + CHUNK]).into())?
        .with_input_fact(1, f32::fact([2, 1, MEMORY]).into())?
        .with_input_fact(2, i64::fact([0_usize; 0]).into())?
        .into_optimized()?
        .into_runnable()?;
    if !judge {
        return Ok((voice, None));
    }
    // tract cannot read the shape names in the turn model's file.
    let turn = onnx()
        .with_ignore_output_shapes(true)
        .with_ignore_value_info(true)
        .model_for_path(file(TURN_MODEL))?
        .with_input_fact(0, f32::fact([1, mel::BANDS, mel::FRAMES]).into())?
        .into_optimized()?
        .into_runnable()?;
    Ok((voice, Some(turn)))
}

fn first(output: &TValue) -> TractResult<f32> {
    output
        .try_as_plain_ram()?
        .as_slice::<f32>()?
        .first()
        .copied()
        .ok_or_else(|| TractError::msg("a model gave no number"))
}

#[derive(Default)]
struct JudgeSlot {
    pending: Option<(u64, Vec<f32>)>,
    closed: bool,
}

fn listen(
    models: &Path,
    waiting: &mut mpsc::Receiver<Sound>,
    heard: &Arc<dyn Fn(Heard) + Send + Sync>,
    judge: bool,
) -> TractResult<()> {
    let (voice, turn) = load(models, judge)?;
    let mut voice = voice.spawn()?;
    let turn_generation = Arc::new(AtomicU64::new(0));
    let judge_slot = Arc::new((Mutex::new(JudgeSlot::default()), Condvar::new()));
    let judge_thread = turn
        .map(|turn| {
            std::thread::Builder::new()
                .name("kodosi-turn".to_owned())
                .spawn({
                    let turn_generation = Arc::clone(&turn_generation);
                    let judge_slot = Arc::clone(&judge_slot);
                    let heard = Arc::clone(heard);
                    move || {
                        let mel = Mel::new();
                        loop {
                            let job = {
                                let (lock, wake) = &*judge_slot;
                                let mut slot = lock.lock().unwrap_or_else(PoisonError::into_inner);
                                while slot.pending.is_none() && !slot.closed {
                                    slot = wake.wait(slot).unwrap_or_else(PoisonError::into_inner);
                                }
                                if slot.closed {
                                    return;
                                }
                                slot.pending.take()
                            };
                            let Some((generation, said)) = job else {
                                continue;
                            };
                            if turn_generation.load(Ordering::Acquire) != generation {
                                continue;
                            }
                            let result = Tensor::from_shape(
                                &[1, mel::BANDS, mel::FRAMES],
                                &mel.picture(&said),
                            )
                            .and_then(|picture| turn.run(tvec!(picture.into())))
                            .and_then(|output| first(&output[0]));
                            if turn_generation.load(Ordering::Acquire) != generation {
                                continue;
                            }
                            match result {
                                Ok(chance) => heard(Heard::Finished(chance >= FINISHED)),
                                Err(error) => heard(Heard::Failed(format!("{error:#}"))),
                            }
                        }
                    }
                })
        })
        .transpose();
    if let Err(error) = judge_thread {
        return Err(TractError::msg(format!(
            "the turn judge of a talk got no thread: {error}"
        )));
    }
    heard(Heard::Ready);
    let rate = tensor0(i64::try_from(mel::RATE)?);
    let mut memory = Tensor::zero::<f32>(&[2, 1, MEMORY])?;
    let mut input = vec![0.0_f32; CONTEXT + CHUNK];
    let mut pending: Vec<f32> = Vec::new();
    let mut recent: VecDeque<f32> = VecDeque::with_capacity(if judge { mel::SAMPLES } else { 0 });
    let (mut words, mut voiced) = (0_usize, 0_usize);
    let (mut speaks, mut run) = (false, 0_u32);
    let mut quiet: Option<u32> = None;
    let outcome: TractResult<()> = (|| {
        while let Some(sound) = waiting.blocking_recv() {
            if judge && sound.new_words {
                words = if speaks { voiced } else { 0 };
                quiet = None;
                turn_generation.fetch_add(1, Ordering::AcqRel);
            }
            pending.extend(sound.samples);
            let (chunks, _) = pending.as_chunks::<CHUNK>();
            for samples in chunks {
                input.copy_within(CHUNK.., 0);
                input[CONTEXT..].copy_from_slice(samples);
                if judge {
                    let expired = (recent.len() + CHUNK).saturating_sub(mel::SAMPLES);
                    recent.drain(..expired);
                    recent.extend(samples);
                    if words > 0 {
                        words = (words + CHUNK).min(mel::SAMPLES);
                    }
                    if speaks {
                        voiced = (voiced + CHUNK).min(mel::SAMPLES);
                    }
                }
                let mut answer = voice.run(tvec!(
                    Tensor::from_shape(&[1, CONTEXT + CHUNK], &input)?.into(),
                    memory.into(),
                    rate.clone().into()
                ))?;
                let chance = first(&answer[0])?;
                memory = answer.remove(1).into_tensor();
                run = if (speaks && chance < NO_VOICE) || (!speaks && chance >= VOICE) {
                    run + 1
                } else {
                    0
                };
                if !speaks && run >= CHUNKS_TO_START {
                    (speaks, run, quiet) = (true, 0, None);
                    turn_generation.fetch_add(1, Ordering::AcqRel);
                    voiced = LEAD.min(recent.len());
                    if words == 0 {
                        words = voiced;
                    }
                    heard(Heard::Voice(true));
                } else if speaks && run >= CHUNKS_TO_STOP {
                    (speaks, run, quiet) = (false, 0, Some(CHUNKS_TO_STOP));
                    heard(Heard::Voice(false));
                } else if judge && let Some(chunks) = quiet.as_mut() {
                    *chunks += 1;
                    if *chunks >= CHUNKS_TO_JUDGE && run == 0 {
                        quiet = None;
                        let generation = turn_generation.fetch_add(1, Ordering::AcqRel) + 1;
                        let said: Vec<f32> =
                            recent.iter().skip(recent.len() - words).copied().collect();
                        let (lock, wake) = &*judge_slot;
                        let mut slot = lock.lock().unwrap_or_else(PoisonError::into_inner);
                        slot.pending = Some((generation, said));
                        wake.notify_one();
                    }
                }
            }
            pending.drain(..chunks.len() * CHUNK);
        }
        Ok(())
    })();
    turn_generation.fetch_add(1, Ordering::AcqRel);
    {
        let (lock, wake) = &*judge_slot;
        let mut slot = lock.lock().unwrap_or_else(PoisonError::into_inner);
        slot.closed = true;
        slot.pending = None;
        wake.notify_one();
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_microphone_queue_keeps_the_boundary_before_the_next_accepted_samples() {
        let (ears, mut waiting) = Ears::channel();
        let microphone = ears.microphone();
        for _ in 0..WAITING {
            microphone.hear(&[0.25]);
        }
        ears.new_words();
        microphone.hear(&[0.5]);
        for _ in 0..WAITING {
            let sound = waiting.try_recv().unwrap();
            assert!(!sound.new_words);
            assert_eq!(sound.samples, [0.25]);
        }
        microphone.hear(&[0.75]);
        microphone.hear(&[1.0]);
        let first = waiting.try_recv().unwrap();
        assert!(first.new_words);
        assert_eq!(first.samples, [0.75]);
        assert!(!waiting.try_recv().unwrap().new_words);
        assert!(waiting.is_empty());
    }

    #[test]
    fn an_idle_microphone_reports_the_boundary_without_waiting_for_more_audio() {
        let (ears, mut waiting) = Ears::channel();
        ears.new_words();
        let sound = waiting.try_recv().unwrap();
        assert!(sound.new_words);
        assert!(sound.samples.is_empty());
        ears.microphone().hear(&[0.5]);
        assert!(!waiting.try_recv().unwrap().new_words);
    }
}
