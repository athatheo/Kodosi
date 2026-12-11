use std::{
    f32::consts::{PI, TAU},
    sync::LazyLock,
};

use super::voice::RATE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cue {
    Ready,
    Heard,
    Working,
    Ended,
}

struct Note {
    pitch: f32,
    at: usize,
    rings: usize,
    loud: f32,
}

const LOW: f32 = 587.33;
const HIGH: f32 = 880.0;
/// A note that starts at once clicks.
const RISE: f32 = 6.0;

const fn note(pitch: f32, at: usize, rings: usize, loud: f32) -> Note {
    Note {
        pitch,
        at,
        rings,
        loud,
    }
}

const READY: &[Note] = &[note(LOW, 0, 170, 0.16), note(HIGH, 95, 260, 0.16)];
const HEARD: &[Note] = &[note(783.99, 0, 150, 0.13)];
const WORKING: &[Note] = &[
    note(392.0, 0, 610, 0.036),
    note(493.88, 380, 580, 0.031),
    note(587.33, 760, 630, 0.024),
    note(440.0, 1180, 640, 0.027),
];
const ENDED: &[Note] = &[note(HIGH, 0, 170, 0.16), note(LOW, 95, 300, 0.16)];

impl Cue {
    const fn notes(self) -> &'static [Note] {
        match self {
            Self::Ready => READY,
            Self::Heard => HEARD,
            Self::Working => WORKING,
            Self::Ended => ENDED,
        }
    }

    pub(super) fn sound(self) -> &'static [f32] {
        static START: LazyLock<Vec<f32>> = LazyLock::new(|| Cue::Ready.render());
        static ACK: LazyLock<Vec<f32>> = LazyLock::new(|| Cue::Heard.render());
        static WAIT: LazyLock<Vec<f32>> = LazyLock::new(|| Cue::Working.render());
        static END: LazyLock<Vec<f32>> = LazyLock::new(|| Cue::Ended.render());
        match self {
            Self::Ready => &START,
            Self::Heard => &ACK,
            Self::Working => &WAIT,
            Self::Ended => &END,
        }
    }

    fn render(self) -> Vec<f32> {
        let samples = |milliseconds: usize| RATE as usize * milliseconds / 1_000;
        let notes = self.notes();
        let length = notes
            .iter()
            .map(|note| note.at + note.rings)
            .max()
            .unwrap_or(0);
        let mut sound = vec![0.0; samples(length)];
        for note in notes {
            let from = samples(note.at);
            let count = samples(note.rings);
            for (index, sample) in sound[from..from + count].iter_mut().enumerate() {
                let (time, rings) = (index as f32 * 1_000.0 / RATE as f32, note.rings as f32);
                let level = if self == Self::Working {
                    (PI * time / rings).sin().powi(2)
                } else {
                    (time / RISE).min(1.0) * (-5.0 * time / rings).exp()
                };
                let turn = TAU * note.pitch * time / 1_000.0;
                let tone = 0.25_f32.mul_add((2.0 * turn).sin(), turn.sin());
                *sample = (note.loud * level).mul_add(tone, *sample);
            }
        }
        sound
    }
}
