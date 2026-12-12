use std::num::NonZeroU32;

use bytes::Bytes;
use opus1::{Application, Bitrate, Channels, OpusDecoder, OpusEncoder, SampleRate};

use super::{FRAMES, MAX_BYTES, Packet, SAMPLES};

pub struct Encoder(OpusEncoder);

impl Encoder {
    pub fn new() -> Option<Self> {
        let mut encoder = OpusEncoder::new(
            SampleRate::Hz48000,
            Channels::Stereo,
            Application::RestrictedLowDelay,
        )
        .ok()?;
        encoder.set_bitrate(Bitrate::BitsPerSecond(NonZeroU32::new(96_000)?));
        encoder.set_complexity(5).ok()?;
        Some(Self(encoder))
    }

    pub fn encode(&mut self, stream: u32, number: u32, samples: &[f32; SAMPLES]) -> Option<Packet> {
        let mut data = [0; MAX_BYTES];
        let len = self.0.encode(samples, FRAMES, &mut data).ok()?;
        Some(Packet {
            stream,
            number,
            opus: Bytes::copy_from_slice(&data[..len]),
        })
    }
}

/// Keep one out-of-order packet for one tick. A second missing interval
/// is concealed by Opus. A longer interruption starts a new audio history.
#[derive(Default)]
pub struct Playback {
    decoder: Option<Box<OpusDecoder>>,
    stream: Option<u32>,
    next: u32,
    pending: Option<Packet>,
}

impl Playback {
    pub fn push(&mut self, message: &Bytes, mut play: impl FnMut(u32, &[i16; SAMPLES])) {
        let Some(packet) = Packet::decode(message) else {
            return;
        };
        // Restricted low delay sends one 10 ms CELT frame. Reject a
        // different duration or a multi-frame payload before decoding.
        if packet.opus[0] & 0x9b != 0x90 {
            return;
        }
        if self.stream != Some(packet.stream) {
            // The app increments its listener number for every unmute.
            if self
                .stream
                .is_some_and(|old| packet.stream.wrapping_sub(old) > i32::MAX as u32)
            {
                return;
            }
            self.stream = Some(packet.stream);
            self.reset(packet.number);
        }
        let gap = packet.number.wrapping_sub(self.next);
        if gap > i32::MAX as u32 {
            return;
        }
        match gap {
            0 => {
                self.write(packet.stream, &packet.opus, &mut play);
                if let Some(early) = self.pending.take() {
                    self.write(early.stream, &early.opus, &mut play);
                }
            }
            1 => self.pending = Some(packet),
            2 => {
                self.write(packet.stream, &[], &mut play);
                let pending = self.pending.take();
                let second = pending.as_ref().map_or(&[][..], |p| p.opus.as_ref());
                self.write(packet.stream, second, &mut play);
                self.write(packet.stream, &packet.opus, &mut play);
            }
            _ => {
                self.reset(packet.number);
                self.write(packet.stream, &packet.opus, &mut play);
            }
        }
    }

    fn reset(&mut self, number: u32) {
        self.next = number;
        self.pending = None;
        if let Some(decoder) = &mut self.decoder {
            decoder.reset_state();
        }
    }

    fn write(&mut self, stream: u32, opus: &[u8], play: &mut impl FnMut(u32, &[i16; SAMPLES])) {
        self.next = self.next.wrapping_add(1);
        if self.decoder.is_none() {
            self.decoder = OpusDecoder::new(SampleRate::Hz48000, Channels::Stereo)
                .ok()
                .map(Box::new);
        }
        let Some(decoder) = self.decoder.as_mut() else {
            return;
        };
        let mut pcm = [0; SAMPLES];
        if matches!(decoder.decode_i16(opus, FRAMES, &mut pcm), Ok(FRAMES)) {
            play(stream, &pcm);
        } else {
            decoder.reset_state();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packets() -> Vec<Packet> {
        let mut encoder = Encoder::new().unwrap();
        (0..9)
            .map(|i| {
                let samples = std::array::from_fn(|j| {
                    let phase = (i as usize * SAMPLES + j) as f32 * 0.029;
                    if j % 2 == 0 {
                        0.25 * phase.sin()
                    } else {
                        0.15 * phase.cos()
                    }
                });
                encoder.encode(9, i, &samples).unwrap()
            })
            .collect()
    }

    fn decode(packets: &[Packet], order: &[usize]) -> Vec<Vec<i16>> {
        let mut audio = Playback::default();
        let mut out = Vec::new();
        for &index in order {
            let packet = &packets[index];
            audio.push(&packet.for_listener(packet.stream), |_, samples| {
                out.push(samples.to_vec())
            });
        }
        out
    }

    #[test]
    fn reordering_and_duplicates_preserve_the_exact_stereo_output() {
        let mut input = packets();
        let reference = decode(&input, &[0, 1, 2, 3, 4, 5]);
        assert_eq!(reference.len(), 6);
        assert!(
            reference[1]
                .chunks_exact(2)
                .any(|s| s[0].abs_diff(s[1]) > 1000)
        );
        assert_eq!(reference, decode(&input, &[0, 2, 2, 1, 2, 4, 3, 5]));
        for (number, packet) in input.iter_mut().enumerate() {
            packet.number = u32::MAX.wrapping_sub(1).wrapping_add(number as u32);
        }
        assert_eq!(reference, decode(&input, &[0, 2, 1, 3, 4, 5]));
    }

    #[test]
    fn short_losses_use_concealment_and_long_losses_do_not_replay_a_backlog() {
        let input = packets();
        let actual = decode(&input, &[0, 2, 3, 6, 1, 5]);
        assert_eq!(actual.len(), 7);
        assert!(actual[1].iter().any(|&sample| sample != 0));
        assert_eq!(decode(&input, &[0, 2, 8]).len(), 2);
    }

    #[test]
    fn an_old_visit_cannot_reset_a_new_one_or_complete_its_pending_packet() {
        let mut input = packets();
        input[4].stream = 10;
        input[5].stream = 10;
        let fresh = decode(&input, &[4, 5]);
        let heard = decode(&input, &[0, 2, 4, 1, 5]);
        assert_eq!(&heard[1..], fresh);
        assert_eq!(heard.len(), 3);
    }
}
