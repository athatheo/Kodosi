//! The turn model reads the picture that Whisper's feature extractor makes: 80 bands of pitch for
//! each hundredth of a second of the last 8 seconds.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

pub(super) const RATE: usize = 16_000;
pub(super) const SAMPLES: usize = 8 * RATE;
pub(super) const BANDS: usize = 80;
pub(super) const FRAMES: usize = SAMPLES / HOP;
const WINDOW: usize = 400;
const HOP: usize = 160;
const BINS: usize = WINDOW / 2 + 1;
const QUIETEST: f32 = 1e-10;

pub(super) struct Mel {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    bands: Vec<(usize, Vec<f32>)>,
}

impl Mel {
    pub(super) fn new() -> Self {
        let turn = std::f32::consts::TAU / WINDOW as f32;
        Self {
            fft: FftPlanner::new().plan_fft_forward(WINDOW),
            window: (0..WINDOW)
                .map(|at| 0.5_f32.mul_add(-(turn * at as f32).cos(), 0.5))
                .collect(),
            bands: bands(),
        }
    }

    /// The turn model wants the silence before a shorter sound, not after it.
    pub(super) fn picture(&self, sound: &[f32]) -> Vec<f32> {
        let sound = &sound[sound.len().saturating_sub(SAMPLES)..];
        let padding = SAMPLES - sound.len();
        let mut wave = Vec::with_capacity(SAMPLES);
        wave.resize(padding, 0.0);
        wave.extend_from_slice(sound);
        let mean = wave.iter().sum::<f32>() / SAMPLES as f32;
        let spread = wave
            .iter()
            .map(|sample| (sample - mean).powi(2))
            .sum::<f32>()
            / SAMPLES as f32;
        let scale = (spread + 1e-7).sqrt().recip();
        for sample in &mut wave {
            *sample = (*sample - mean) * scale;
        }
        // Whisper puts each frame's middle on a sample and mirrors the sound at its ends.
        let half = WINDOW / 2;
        let at = |index: usize| {
            if index < half {
                wave[half - index]
            } else if index < half + SAMPLES {
                wave[index - half]
            } else {
                wave[2 * SAMPLES + half - index - 2]
            }
        };
        let mut picture = vec![0.0; BANDS * FRAMES];
        let mut frame = vec![Complex32::default(); WINDOW];
        let mut scratch = vec![Complex32::default(); self.fft.get_inplace_scratch_len()];
        let mut power = [0.0_f32; BINS];
        let mut loudest = f32::MIN;
        // Windows entirely in the padding are identical, even after normalization.
        // Keep the last such window and every window that overlaps the sound.
        let skip = padding.saturating_sub(half) / HOP;
        for number in skip..FRAMES {
            for (index, (value, weight)) in frame.iter_mut().zip(&self.window).enumerate() {
                *value = Complex32::new(at(number * HOP + index) * weight, 0.0);
            }
            self.fft.process_with_scratch(&mut frame, &mut scratch);
            for (power, value) in power.iter_mut().zip(&frame) {
                *power = value.norm_sqr();
            }
            for (band, (first, weights)) in self.bands.iter().enumerate() {
                let energy: f32 = weights
                    .iter()
                    .zip(&power[*first..])
                    .map(|(weight, power)| weight * power)
                    .sum();
                let loudness = energy.max(QUIETEST).log10();
                loudest = loudest.max(loudness);
                picture[band * FRAMES + number] = loudness;
            }
        }
        for band in picture.chunks_exact_mut(FRAMES) {
            for loudness in &mut band[skip..] {
                *loudness = (loudness.max(loudest - 8.0) + 4.0) / 4.0;
            }
            let silence = band[skip];
            band[..skip].fill(silence);
        }
        picture
    }
}

/// Whisper uses the mel scale of Slaney's Auditory Toolbox, with bands of the same area.
fn bands() -> Vec<(usize, Vec<f32>)> {
    const STEP: f64 = 200.0 / 3.0;
    const BEND: f64 = 1_000.0;
    let log_step = 6.4_f64.ln() / 27.0;
    let to_mel = |hertz: f64| {
        if hertz < BEND {
            hertz / STEP
        } else {
            BEND / STEP + (hertz / BEND).ln() / log_step
        }
    };
    let to_hertz = |mel: f64| {
        if mel < BEND / STEP {
            mel * STEP
        } else {
            BEND * ((mel - BEND / STEP) * log_step).exp()
        }
    };
    let top = (RATE / 2) as f64;
    let edges: Vec<f64> = (0..BANDS + 2)
        .map(|edge| to_hertz(to_mel(top) * edge as f64 / (BANDS + 1) as f64))
        .collect();
    (0..BANDS)
        .map(|band| {
            let (low, middle, high) = (edges[band], edges[band + 1], edges[band + 2]);
            let area = 2.0 / (high - low);
            let weights: Vec<f32> = (0..BINS)
                .map(|bin| {
                    let hertz = top * bin as f64 / (BINS - 1) as f64;
                    let rise = (hertz - low) / (middle - low);
                    let fall = (high - hertz) / (high - middle);
                    (rise.min(fall).max(0.0) * area) as f32
                })
                .collect();
            let first = weights.iter().position(|weight| *weight > 0.0).unwrap_or(0);
            let last = weights
                .iter()
                .rposition(|weight| *weight > 0.0)
                .unwrap_or(0);
            (first, weights[first..=last].to_vec())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_matches_explicit_silence_even_where_the_first_window_overlaps_speech() {
        let mel = Mel::new();
        let mut wave = vec![0.0; SAMPLES];
        let edge = WINDOW / 2 + HOP;
        for padding in [
            SAMPLES,
            SAMPLES - 1,
            SAMPLES - RATE,
            edge + 1,
            edge,
            edge - 1,
        ] {
            if padding < SAMPLES {
                wave[padding] = 0.75;
            }
            let short = mel.picture(&wave[padding..]);
            let full = mel.picture(&wave);
            assert!(
                short == full,
                "the picture changed at {padding} samples of silence"
            );
        }
    }

    /// The numbers come from the feature extractor of the Whisper models for the same tone.
    #[test]
    fn the_picture_of_a_tone_matches_the_one_that_the_turn_model_learned_from() {
        let tone: Vec<f32> = (0..3 * RATE)
            .map(|at| (std::f32::consts::TAU * 440.0 * at as f32 / RATE as f32).sin() * 0.5)
            .collect();
        let picture = Mel::new().picture(&tone);
        assert_eq!(picture.len(), BANDS * FRAMES);
        for (band, frame, expected) in EXPECTED {
            let value = picture[band * FRAMES + frame];
            assert!(
                (value - expected).abs() < 2e-3,
                "band {band}, frame {frame}: {value} is not {expected}"
            );
        }
    }

    const EXPECTED: [(usize, usize, f32); 8] = [
        (0, 0, -0.2295),
        (11, 600, 1.7705),
        (12, 799, 1.6295),
        (5, 499, 0.6837),
        (13, 500, 1.4345),
        (20, 650, -0.2295),
        (30, 520, -0.2295),
        (79, 700, -0.2295),
    ];
}
