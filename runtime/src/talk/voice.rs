//! Dosi's voice. Sentences go in, and their sound comes out in the same order, made on this device
//! or by Soniox.

mod cloud;
mod local;

use std::{
    collections::{HashSet, VecDeque},
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};

use tokio::sync::{Notify, mpsc, watch};

use super::{Message, cue::Cue};
use crate::speech::{Client, Emotion, Input, VOICE_RATE as RATE};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sound<'a> {
    Part { sentence: u64, samples: &'a [f32] },
    End { sentence: u64 },
    Hush,
}

/// The voice and runtime threads call this function. Calls for one wave cannot overlap.
pub type Speaker = Arc<dyn Fn(u64, Sound<'_>) + Send + Sync>;

pub(super) const CUE: u64 = u32::MAX as u64;
pub(super) const END_CUE: u64 = CUE - 1;
pub(super) const LINE: u64 = 0;

struct Order {
    wave: u64,
    sentence: u64,
    say: Say,
}

enum Say {
    Words {
        text: String,
        /// English if nothing else is known.
        language: Option<String>,
        emotion: Option<Emotion>,
    },
    Sound(&'static [f32]),
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Order>,
    /// The wave of the order whose sound is made now.
    active: Option<u64>,
    /// Which sound the device plays. It drops what it has of an earlier one.
    playback: u64,
    speech: Option<u64>,
    /// Sentences that broke off.
    incomplete: HashSet<u64>,
    /// The speech service knows that Dosi's voice sounds.
    echoing: bool,
    pulse: Option<u64>,
    closed: bool,
}

impl Queue {
    fn next(&mut self) -> Option<Order> {
        let order = self.pending.pop_front();
        self.active = order.as_ref().map(|order| order.wave);
        order
    }

    fn hush(&mut self) -> u64 {
        self.pulse = None;
        self.speech = None;
        self.incomplete.clear();
        self.playback += 1;
        self.playback
    }
}

struct Orders {
    speaker: Speaker,
    // Always lock `emit` before `queue` so speaker callbacks stay ordered with wave bumps.
    emit: Mutex<()>,
    queue: Mutex<Queue>,
    /// Counts how often the person stopped Dosi. Orders from before do not count any more.
    wave: watch::Sender<u64>,
    /// Wakes the thread of a voice on this device, or the task of one at Soniox.
    ready: Condvar,
    cloud: Option<Cloud>,
}

struct Cloud {
    ready: Notify,
    echo: mpsc::Sender<Input>,
}

impl Orders {
    fn new(speaker: Speaker, cloud: Option<Cloud>) -> Self {
        Self {
            speaker,
            emit: Mutex::default(),
            queue: Mutex::default(),
            wave: watch::Sender::new(0),
            ready: Condvar::new(),
            cloud,
        }
    }

    fn emit(&self) -> MutexGuard<'_, ()> {
        self.emit.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wave(&self) -> u64 {
        *self.wave.borrow()
    }

    fn wake(&self) {
        match &self.cloud {
            Some(cloud) => cloud.ready.notify_one(),
            None => self.ready.notify_one(),
        }
    }

    /// Waits for the next order. There is none once the voice is gone.
    fn wait(&self) -> Option<Order> {
        let mut queue = self.lock();
        queue.active = None;
        while queue.pending.is_empty() && !queue.closed {
            let woken = self.ready.wait(queue);
            queue = woken.unwrap_or_else(PoisonError::into_inner);
        }
        queue.next()
    }

    /// Plays a sound that is there already.
    fn play(&self, wave: u64, sentence: u64, samples: &[f32]) {
        (self.speaker)(wave, Sound::Part { sentence, samples });
        (self.speaker)(wave, Sound::End { sentence });
    }

    /// Drops what waits and what sounds.
    fn clear(&self, close: bool) -> u64 {
        let mut queue = self.lock();
        queue.pending.clear();
        queue.closed = close;
        self.wave.send_modify(|wave| *wave += 1);
        self.wake();
        self.end_segment(&mut queue);
        queue.hush()
    }

    fn end_segment(&self, queue: &mut Queue) {
        if std::mem::take(&mut queue.echoing) {
            self.echo(String::new(), true);
        }
    }

    /// Tells the speech service what the microphone hears of Dosi's voice.
    fn echo(&self, text: String, end: bool) -> bool {
        let cloud = self.cloud.as_ref();
        cloud.is_some_and(|cloud| cloud.echo.try_send(Input::Agent { text, end }).is_ok())
    }
}

/// An order whose sound the device gets now.
struct Playing<'a> {
    orders: &'a Orders,
    order: &'a Order,
    /// Where it sounds, once it began.
    wave: Option<u64>,
}

impl<'a> Playing<'a> {
    const fn new(orders: &'a Orders, order: &'a Order) -> Self {
        Self {
            orders,
            order,
            wave: None,
        }
    }

    fn current(&self) -> bool {
        self.order.wave == self.orders.wave()
    }

    /// The next part of the sound, with the words in it as far as they are known.
    fn part(&mut self, samples: &[f32], words: String) {
        let _emit = self.orders.emit();
        if samples.is_empty() || !self.current() {
            return;
        }
        let wave = match self.wave {
            Some(wave) => wave,
            None => self.begin(),
        };
        if !words.is_empty() && self.orders.echo(words, false) {
            self.orders.lock().echoing = true;
        }
        let sentence = self.order.sentence;
        (self.orders.speaker)(wave, Sound::Part { sentence, samples });
    }

    /// Speech cuts off the sound that plays while the person waits.
    fn begin(&mut self) -> u64 {
        let mut queue = self.orders.lock();
        let waited = queue.pulse.is_some();
        if waited {
            queue.hush();
        }
        if matches!(self.order.say, Say::Words { .. }) {
            queue.speech = Some(self.order.sentence);
        }
        let wave = queue.playback;
        drop(queue);
        if waited {
            (self.orders.speaker)(wave, Sound::Hush);
        }
        self.wave = Some(wave);
        wave
    }

    fn end(self, incomplete: bool) {
        let _emit = self.orders.emit();
        if !self.current() {
            return;
        }
        let sentence = self.order.sentence;
        let mut queue = self.orders.lock();
        // The device still has audio queued. Retire this sentence only on its playback callback.
        if incomplete {
            queue.incomplete.insert(sentence);
        }
        let wave = self.wave.unwrap_or(queue.playback);
        drop(queue);
        (self.orders.speaker)(wave, Sound::End { sentence });
    }
}

pub(super) struct Voice {
    orders: Arc<Orders>,
}

impl Voice {
    pub(super) fn start(
        models: &Path,
        speaker: Speaker,
        messages: mpsc::UnboundedSender<Message>,
    ) -> Self {
        let orders = Arc::new(Orders::new(speaker, None));
        let (models, made, told) = (models.to_owned(), Arc::clone(&orders), messages.clone());
        let thread = std::thread::Builder::new()
            .name("kodosi-voice".to_owned())
            .spawn(move || {
                if let Err(error) = local::speak(&models, &made, &told) {
                    drop(told.send(Message::broken(error)));
                }
            });
        if let Err(error) = thread {
            drop(messages.send(Message::broken(error)));
        }
        Self { orders }
    }

    pub(super) fn soniox(
        speaker: Speaker,
        client: Client,
        echo: mpsc::Sender<Input>,
        messages: mpsc::UnboundedSender<Message>,
    ) -> Self {
        let cloud = Cloud {
            ready: Notify::new(),
            echo,
        };
        let orders = Arc::new(Orders::new(speaker, Some(cloud)));
        let made = Arc::clone(&orders);
        tokio::spawn(async move {
            if let Err(error) = cloud::generate(&client, &made).await {
                drop(messages.send(Message::Failed(error.text())));
            }
        });
        Self { orders }
    }

    pub(super) fn say(
        &self,
        sentence: u64,
        text: String,
        language: Option<String>,
        emotion: Option<Emotion>,
    ) {
        let words = Say::Words {
            text,
            language,
            emotion,
        };
        self.order(sentence, words);
    }

    pub(super) fn cue(&self, cue: Cue) {
        let sentence = if cue == Cue::Ended { END_CUE } else { CUE };
        self.order(sentence, Say::Sound(cue.sound()));
    }

    fn order(&self, sentence: u64, say: Say) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        let wave = self.orders.wave();
        // A cue does not wait for the voice if no words are before it.
        if let Say::Sound(samples) = say
            && queue.active != Some(wave)
            && queue.pending.is_empty()
        {
            let wave = queue.playback;
            drop(queue);
            return self.orders.play(wave, sentence, samples);
        }
        queue.pending.push_back(Order {
            wave,
            sentence,
            say,
        });
        self.orders.wake();
    }

    /// Plays the sound for a person who waits, unless words sound.
    pub(super) fn pulse(&self, sentence: u64) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        if queue.speech.is_some() || queue.pulse.is_some() {
            return;
        }
        queue.pulse = Some(sentence);
        let wave = queue.playback;
        drop(queue);
        self.orders.play(wave, sentence, Cue::Working.sound());
    }

    pub(super) fn stop_pulse(&self, sentence: u64) {
        let _emit = self.orders.emit();
        let mut queue = self.orders.lock();
        if queue.pulse == Some(sentence) {
            let wave = queue.hush();
            drop(queue);
            (self.orders.speaker)(wave, Sound::Hush);
        }
    }

    /// The device played a sentence to its end. Says whether that was all of it.
    pub(super) fn played(&self, sentence: u64) -> bool {
        let mut queue = self.orders.lock();
        if queue.speech.take_if(|id| *id == sentence).is_some() && sentence == LINE {
            self.orders.end_segment(&mut queue);
        }
        queue.pulse.take_if(|id| *id == sentence);
        !queue.incomplete.remove(&sentence)
    }

    pub(super) fn end_segment(&self) {
        self.orders.end_segment(&mut self.orders.lock());
    }

    pub(super) fn hush(&self) {
        let _emit = self.orders.emit();
        (self.orders.speaker)(self.orders.clear(false), Sound::Hush);
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        let _emit = self.orders.emit();
        self.orders.clear(true);
    }
}

#[cfg(test)]
#[test]
fn nothing_of_an_answer_sounds_after_a_hush_and_a_sound_of_waiting_never_cuts_it() {
    let played = Arc::new(Mutex::new(Vec::new()));
    let output = Arc::clone(&played);
    let voice = Voice {
        orders: Arc::new(Orders::new(
            Arc::new(move |wave, sound| {
                output.lock().unwrap().push(match sound {
                    Sound::Part { sentence, .. } => (wave, Some(sentence)),
                    Sound::End { .. } => return,
                    Sound::Hush => (wave, None),
                });
            }),
            None,
        )),
    };
    let sounds = || std::mem::take(&mut *played.lock().unwrap());
    for sentence in 1..=3 {
        voice.say(sentence, "Words.".into(), None, None);
    }
    let first = voice.orders.wait().unwrap();
    let mut first = Playing::new(&voice.orders, &first);
    voice.pulse(9);
    first.part(&[1.], String::new());
    voice.pulse(10);
    first.part(&[1.], String::new());
    assert_eq!(
        sounds(),
        [(0, Some(9)), (1, None), (1, Some(1)), (1, Some(1))]
    );
    let second = voice.orders.wait().unwrap();
    voice.hush();
    voice.cue(Cue::Ended);
    first.part(&[1.], String::new());
    Playing::new(&voice.orders, &second).part(&[1.], String::new());
    assert_eq!(sounds(), [(2, None), (2, Some(END_CUE))]);
    assert!(voice.orders.lock().pending.is_empty());
}
