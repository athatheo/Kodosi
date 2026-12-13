use std::{os::raw::c_int, time::Instant};

use bytes::Bytes;
use openh264::{
    OpenH264API,
    encoder::{
        BitRate, Encoder as H264, EncoderConfig, FrameRate, FrameType, QpRange, RateControlMode,
        UsageType, VuiConfig,
    },
    formats::YUVSlices,
};
use openh264_sys2::{
    ENCODER_OPTION, ENCODER_OPTION_BITRATE, ENCODER_OPTION_FRAME_RATE, ENCODER_OPTION_MAX_BITRATE,
    LAYER_NUM, SBitrateInfo, SPATIAL_LAYER_0, SPATIAL_LAYER_ALL, cmResultSuccess,
};
use stream::{Codec, Encoded, FrameKind, Region};

use crate::{
    Output, Pace, RETRY, due,
    pixels::{self, Pixels, Shared},
    refine::{Cleanup, Convergence, PASS_EVERY, STILL, frame_budget},
    retry_after,
};

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod nvenc;

#[derive(Default)]
struct Planes {
    luma: Vec<u8>,
    blue: Vec<u8>,
    red: Vec<u8>,
    width: usize,
    height: usize,
}

impl Planes {
    fn new(width: usize, height: usize) -> Self {
        let mut planes = Self::default();
        planes.resize(width, height);
        planes
    }

    fn resize(&mut self, width: usize, height: usize) {
        let chroma = (width / 2) * (height / 2);
        self.width = width;
        self.height = height;
        self.luma.resize(width * height, 16);
        self.blue.resize(chroma, 128);
        self.red.resize(chroma, 128);
    }

    fn read(&mut self, bgra: &[u8]) -> Result<(), yuv::YuvError> {
        use yuv::{
            BufferStoreMut::Borrowed, YuvConversionMode, YuvPlanarImageMut, YuvRange,
            YuvStandardMatrix,
        };

        let (width, height) = (self.width as u32, self.height as u32);
        let mut planes = YuvPlanarImageMut {
            y_plane: Borrowed(&mut self.luma),
            u_plane: Borrowed(&mut self.blue),
            v_plane: Borrowed(&mut self.red),
            y_stride: width,
            u_stride: width / 2,
            v_stride: width / 2,
            width,
            height,
        };
        yuv::bgra_to_yuv420(
            &mut planes,
            bgra,
            width * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Professional,
        )
    }

    fn slices(&self) -> YUVSlices<'_> {
        YUVSlices::new(
            (&self.luma, &self.blue, &self.red),
            (self.width, self.height),
            (self.width, self.width / 2, self.width / 2),
        )
    }
}

struct Running {
    encoder: Compressor,
    planes: Planes,
}

enum Compressor {
    Software {
        encoder: H264,
        pace: Pace,
    },
    #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
    Nvidia(Box<nvenc::Session>),
}

impl Running {
    fn start(width: usize, height: usize, bitrate: u32, pace: Pace) -> Option<Self> {
        let planes = Planes::new(width, height);
        #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
        if let Some(session) = nvenc::Session::open(width, height, bitrate, pace) {
            return Some(Self {
                encoder: Compressor::Nvidia(session),
                planes,
            });
        }
        let encoder = software(bitrate, pace)?;
        Some(Self {
            encoder: Compressor::Software { encoder, pace },
            planes,
        })
    }

    fn resize(&mut self, _picture: &Pixels, _bitrate: u32, _pace: Pace) -> bool {
        #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
        if let Compressor::Nvidia(session) = &mut self.encoder
            && session.resize(_picture.width, _picture.height, _bitrate, _pace)
        {
            self.planes.resize(_picture.width, _picture.height);
            return true;
        }
        false
    }
}

impl Compressor {
    fn bitrate(&mut self, from: u32, to: u32) -> bool {
        match self {
            Self::Software { encoder, .. } => set_bitrate(encoder, from, to),
            // NVENC takes frame rate and bitrate in a single reconfiguration before submission.
            #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
            Self::Nvidia(_) => true,
        }
    }

    fn encode(
        &mut self,
        planes: &Planes,
        pace: Pace,
        key: bool,
        _bitrate: u32,
        _fresh: bool,
    ) -> Result<(Vec<u8>, bool), String> {
        match self {
            Self::Software {
                encoder,
                pace: current,
            } => {
                if *current != pace && set_frame_rate(encoder, pace) {
                    *current = pace;
                }
                packet(encoder, planes, key)
            }
            #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
            Self::Nvidia(session) => {
                if let Some(frame) = session.encode(planes, pace, key, _bitrate, _fresh) {
                    return Ok(frame);
                }
                // Keep this very picture, even if it is a retry and capture has gone idle.
                // A new IDR replaces the receiver's old sequence and reference pictures.
                let mut encoder =
                    software(_bitrate, pace).ok_or("software fallback failed to start")?;
                let frame = packet(&mut encoder, planes, true)?;
                *self = Self::Software { encoder, pace };
                Ok(frame)
            }
        }
    }
}

fn packet(encoder: &mut H264, planes: &Planes, key: bool) -> Result<(Vec<u8>, bool), String> {
    if key {
        encoder.force_intra_frame();
    }
    let stream = encoder
        .encode(&planes.slices())
        .map_err(|error| error.to_string())?;
    Ok((
        stream.to_vec(),
        matches!(stream.frame_type(), FrameType::IDR | FrameType::I),
    ))
}

fn hertz(frame_rate: u32) -> f32 {
    f32::from(u16::try_from(frame_rate).unwrap_or(u16::MAX))
}

fn software(bitrate: u32, pace: Pace) -> Option<H264> {
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(bitrate))
        .max_frame_rate(FrameRate::from_hz(hertz(pace.frame_rate())))
        .usage_type(UsageType::ScreenContentRealTime)
        .adaptive_quantization(false)
        .background_detection(false)
        // Match Planes::read in the first sequence header and after a resize.
        .vui(VuiConfig::bt709())
        .rate_control_mode(RateControlMode::Bitrate)
        // OpenH264's screen-content mode turns a min QP of 0 into 26..35, capping text near 43 dB.
        .qp(QpRange::new(12, 40))
        .skip_frames(true);
    H264::with_api_config(OpenH264API::from_source(), config).ok()
}

fn set_bitrate(encoder: &mut H264, from: u32, to: u32) -> bool {
    let highest = (ENCODER_OPTION_MAX_BITRATE, SPATIAL_LAYER_0);
    let target = (ENCODER_OPTION_BITRATE, SPATIAL_LAYER_ALL);
    let order = if to > from {
        [highest, target]
    } else {
        [target, highest]
    };
    order
        .into_iter()
        .all(|(option, layer)| set_option(encoder, option, layer, to))
}

fn set_frame_rate(encoder: &mut H264, pace: Pace) -> bool {
    let mut rate = hertz(pace.frame_rate());
    // SAFETY: the option takes a float, which lives for the call.
    unsafe {
        encoder
            .raw_api()
            .set_option(ENCODER_OPTION_FRAME_RATE, (&raw mut rate).cast())
            == cmResultSuccess
    }
}

fn set_option(encoder: &mut H264, option: ENCODER_OPTION, layer: LAYER_NUM, bitrate: u32) -> bool {
    let mut info = SBitrateInfo {
        iLayer: layer,
        iBitrate: c_int::try_from(bitrate).unwrap_or(c_int::MAX),
    };
    // SAFETY: both options take an `SBitrateInfo`, which lives for the call.
    unsafe { encoder.raw_api().set_option(option, (&raw mut info).cast()) == cmResultSuccess }
}

pub(crate) fn work(bitrate: u32, pace: Pace, output: &dyn Output, shared: &Shared) {
    let mut worker = Worker {
        output,
        shared,
        bitrate,
        pace,
        pictured_at: None,
        running: None,
        region: None,
        lost: false,
        missing: false,
        again: None,
        refusals: 0,
        cleanup: Cleanup::default(),
        pass_at: None,
        sharpening: Convergence::default(),
    };
    while let Some(work) = worker.next() {
        if !worker.code(work) {
            return;
        }
    }
}

struct Work {
    picture: Option<Pixels>,
    changed: f64,
    asked: bool,
    bitrate: Option<u32>,
    again: bool,
    pass: bool,
}

struct Worker<'a> {
    output: &'a dyn Output,
    shared: &'a Shared,
    bitrate: u32,
    pace: Pace,
    pictured_at: Option<Instant>,
    running: Option<Running>,
    region: Option<Region>,
    lost: bool,
    missing: bool,
    again: Option<Instant>,
    refusals: u32,
    cleanup: Cleanup,
    pass_at: Option<Instant>,
    sharpening: Convergence,
}

impl Worker<'_> {
    fn next(&mut self) -> Option<Work> {
        let shared = self.shared;
        let mut slot = pixels::lock(shared);
        loop {
            if slot.stop {
                return None;
            }
            if let Some(pace) = slot.pace.take() {
                self.pace = pace;
            }
            let now = Instant::now();
            let wake = if slot.picture.is_some() {
                match due(self.pace, self.pictured_at, now) {
                    Err(at) if !slot.key => Some(at),
                    _ => break,
                }
            } else {
                if slot.key && self.running.is_some() {
                    break;
                }
                let wake = self.again.into_iter().chain(self.pass_at).min();
                if wake.is_some_and(|at| at <= now) {
                    break;
                }
                wake
            };
            slot = pixels::wait(shared, slot, wake);
        }
        let now = Instant::now();
        let picture = slot.picture.take();
        if picture.is_some() {
            self.pictured_at = Some(now);
        }
        let again = self.again.is_some_and(|at| at <= now);
        if again || picture.is_some() {
            self.again = None;
        }
        let pass = picture.is_none() && !again && self.pass_at.is_some_and(|at| at <= now);
        if pass {
            self.pass_at = None;
        }
        Some(Work {
            picture,
            changed: std::mem::take(&mut slot.changed),
            asked: std::mem::take(&mut slot.key),
            bitrate: slot.bitrate.take(),
            again,
            pass,
        })
    }

    fn code(&mut self, work: Work) -> bool {
        let previous = self.bitrate;
        if let Some(bitrate) = work.bitrate {
            self.bitrate = bitrate;
        }
        let mut key = work.asked || self.lost;
        let fresh = work.picture.is_some();
        match work.picture {
            Some(picture) => {
                let Some(started) = self.take(picture, work.changed, previous) else {
                    return false;
                };
                key |= started;
            }
            None if work.again || work.pass || work.asked => self.keep_bitrate(previous),
            None => return true,
        }
        let Some(running) = self.running.as_mut() else {
            return true;
        };
        let (data, key_frame) =
            match running
                .encoder
                .encode(&running.planes, self.pace, key, self.bitrate, fresh)
            {
                Ok(frame) => frame,
                Err(problem) => {
                    self.output
                        .failed(format!("the encoder refused a picture: {problem}"));
                    return false;
                }
            };
        self.send(data, key_frame, key, work.pass);
        true
    }

    fn take(&mut self, picture: Pixels, changed: f64, previous: u32) -> Option<bool> {
        let bitrate = self.bitrate;
        let fits = self.running.as_mut().is_some_and(|running| {
            (running.planes.width, running.planes.height) == (picture.width, picture.height)
                && (bitrate == previous || running.encoder.bitrate(previous, bitrate))
        });
        if !fits
            && !self
                .running
                .as_mut()
                .is_some_and(|running| running.resize(&picture, bitrate, self.pace))
        {
            // Release the old session first. Some drivers limit concurrent encoders.
            self.running = None;
            self.running = Running::start(picture.width, picture.height, bitrate, self.pace);
            if self.running.is_none() {
                self.output.failed("the encoder did not start".to_owned());
                return None;
            }
        }
        if let Err(error) = self.running.as_mut()?.planes.read(&picture.bgra) {
            self.output
                .failed(format!("the encoder could not convert a picture: {error}"));
            return None;
        }
        self.region = picture.region;
        pixels::lock(self.shared).spare = picture.bgra;
        self.sharpening = Convergence::default();
        self.pass_at = self.cleanup.drawn(changed).then(|| Instant::now() + STILL);
        self.missing = true;
        // A resized session also starts a new sequence for the decoder.
        Some(!fits)
    }

    fn keep_bitrate(&mut self, previous: u32) {
        let bitrate = self.bitrate;
        let Some(running) = self.running.as_mut().filter(|_| bitrate != previous) else {
            return;
        };
        if !running.encoder.bitrate(previous, bitrate) {
            pixels::lock(self.shared).bitrate.get_or_insert(bitrate);
            self.bitrate = previous;
        }
    }

    fn send(&mut self, data: Vec<u8>, key_frame: bool, key: bool, pass: bool) {
        let retry = Instant::now() + RETRY;
        if data.is_empty() {
            self.lost = key;
            if self.lost || self.missing {
                self.again = Some(retry);
            }
            if pass {
                self.passed(false);
            }
            return;
        }
        let size = data.len();
        let taken = self.output.frame(Encoded {
            codec: Codec::H264,
            kind: if key_frame {
                FrameKind::Key
            } else {
                FrameKind::Delta
            },
            mark: None,
            region: self.region,
            data: Bytes::from(data),
        });
        self.lost = !taken;
        if self.lost {
            self.refusals += 1;
            self.again = Some(Instant::now() + retry_after(self.refusals));
        } else {
            self.refusals = 0;
            self.missing = false;
        }
        if pass {
            let clean = self
                .sharpening
                .refined(size, frame_budget(self.bitrate, self.pace));
            self.passed(clean);
        }
    }

    fn passed(&mut self, clean: bool) {
        self.pass_at = self
            .cleanup
            .refined(clean)
            .then(|| Instant::now() + PASS_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use openh264_sys2::{ENCODER_OPTION_SVC_ENCODE_PARAM_EXT, SEncParamExt, cmResultSuccess};

    use super::{Pace, Planes, software};

    fn converted(blue: u8, green: u8, red: u8) -> (u8, u8, u8) {
        let mut planes = Planes::new(2, 2);
        planes.read(&[blue, green, red, 255].repeat(4)).unwrap();
        (planes.luma[0], planes.blue[0], planes.red[0])
    }

    #[test]
    fn colours_land_on_the_bt709_limited_range_values_that_decoders_expect() {
        assert_eq!(converted(0, 0, 0), (16, 128, 128));
        assert_eq!(converted(255, 255, 255), (235, 128, 128));
        assert_eq!(converted(0, 0, 255), (63, 102, 240));
        assert_eq!(converted(0, 255, 0), (173, 42, 26));
        assert_eq!(converted(255, 0, 0), (32, 240, 118));
    }

    #[test]
    fn the_first_picture_signals_the_same_limited_range_bt709_as_the_pixels() {
        let mut encoder = software(2_000_000, Pace::Acting).unwrap();
        encoder.encode(&Planes::new(320, 180).slices()).unwrap();
        let mut params = SEncParamExt::default();
        // SAFETY: The encoder is initialized and the option writes one SEncParamExt.
        let result = unsafe {
            encoder.raw_api().get_option(
                ENCODER_OPTION_SVC_ENCODE_PARAM_EXT,
                (&raw mut params).cast(),
            )
        };
        assert_eq!(result, cmResultSuccess);
        let layer = &params.sSpatialLayers[0];
        assert!(layer.bVideoSignalTypePresent && layer.bColorDescriptionPresent);
        assert!(!layer.bFullRange);
        assert_eq!(layer.uiColorPrimaries, 1);
        assert_eq!(layer.uiTransferCharacteristics, 1);
        assert_eq!(layer.uiColorMatrix, 1);
    }
}
