use std::f32::consts::TAU;

use super::voice::RATE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cue {
    Ready,
    Heard,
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
const ENDED: &[Note] = &[note(HIGH, 0, 170, 0.16), note(LOW, 95, 300, 0.16)];

impl Cue {
    const fn notes(self) -> &'static [Note] {
        match self {
            Self::Ready => READY,
            Self::Heard => HEARD,
            Self::Ended => ENDED,
        }
    }

    pub(super) fn sound(self) -> Vec<f32> {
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
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a note has a few thousand samples"
                )]
                let (time, rings) = (index as f32 * 1_000.0 / RATE as f32, note.rings as f32);
                let level = (time / RISE).min(1.0) * (-5.0 * time / rings).exp();
                let turn = TAU * note.pitch * time / 1_000.0;
                let tone = 0.25_f32.mul_add((2.0 * turn).sin(), turn.sin());
                *sample = (note.loud * level).mul_add(tone, *sample);
            }
        }
        sound
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cue_is_short_soft_and_starts_and_ends_without_a_click() {
        for cue in [Cue::Ready, Cue::Heard, Cue::Ended] {
            let sound = cue.sound();
            assert!(sound.len() <= RATE as usize / 2, "{cue:?} is too long");
            let loudest = sound
                .iter()
                .fold(0.0_f32, |most, sample| most.max(sample.abs()));
            assert!(
                (0.05..0.25).contains(&loudest),
                "{cue:?} peaks at {loudest}"
            );
            assert!(sound[0].abs() < 0.001 && sound[sound.len() - 1].abs() < 0.002);
        }
    }
}
