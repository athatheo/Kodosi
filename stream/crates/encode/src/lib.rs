//! Video encoders, chosen at run time from what the computer has: `VideoToolbox` on the Mac,
//! VA-API on Linux graphics that encode H.264, `OpenH264` elsewhere. Each encoder codes new
//! pictures at the stream's pace and sharpens a still picture on its own with passes that encode
//! it again. On Linux, VA-API also takes the compositor's frames where they are, on the GPU.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub use stream::{Codec, Encoded, Format, FrameKind, Pace, Region};

#[cfg(not(target_os = "macos"))]
mod openh264;
#[cfg(not(target_os = "macos"))]
mod pixels;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod rate;
#[cfg(not(target_os = "macos"))]
mod refine;
#[cfg(target_os = "linux")]
mod vaapi;
#[cfg(target_os = "macos")]
mod videotoolbox;

/// The highest pace, which the capture keeps and which decoders are told to expect.
const FRAME_RATE: u32 = Pace::Acting.frame_rate();
/// Delay before the last picture is encoded again after the encoder or its consumer dropped one,
/// so viewers still get the latest state when the source goes idle.
const RETRY: Duration = Duration::from_millis(100);

/// Delay before the next try after the consumer refused `refusals` frames in a row. A consumer
/// that stays full, as on a busy computer, gets fewer of the keyframes it cannot take.
fn retry_after(refusals: u32) -> Duration {
    RETRY * 2_u32.pow(refusals.clamp(1, 4) - 1)
}

/// Whether a new picture may be coded now, `last` being when the last new one was, or else when
/// the one that waits is due. A capture keeps the highest pace, and its pictures come up to half
/// of its frame time early or late: one that little early passes at once, and one that came
/// sooner waits until that little after its frame time, so that a newer picture replaces it
/// first. At a lower pace, every second picture of the capture passes as it comes, never every
/// third.
fn due(pace: Pace, last: Option<Instant>, now: Instant) -> Result<(), Instant> {
    let Some(last) = last else {
        return Ok(());
    };
    let slack = Pace::Acting.frame_time() / 2;
    let frame = last + pace.frame_time();
    (now + slack >= frame).ok_or(frame + slack)
}

/// Where an encoder sends its frames.
pub trait Output: Send + Sync + 'static {
    /// Returns false when the frame could not be queued, so the encoder sends a keyframe next.
    fn frame(&self, frame: Encoded) -> bool;
    fn failed(&self, problem: String);
    /// The encoder lost the newest picture, which only the GPU held, and needs it again as
    /// pixels: encoding moved from the GPU to software.
    fn redraw(&self) {}
}

#[derive(Clone, Copy)]
pub enum Picture<'a> {
    /// BGRA rows without padding.
    Pixels {
        bgra: &'a [u8],
        width: usize,
        height: usize,
    },
    /// A BGRA `IOSurfaceRef` that stays valid only during the call.
    #[cfg(target_os = "macos")]
    Surface(*mut std::ffi::c_void),
    /// A `CVPixelBufferRef` in BT.709 video-range NV12 (`420v`), which the encoder takes as it is
    /// and holds until it has encoded it.
    #[cfg(target_os = "macos")]
    Nv12(*mut std::ffi::c_void),
}

/// A frame of four bytes a pixel in one plane of a GPU's memory, as a compositor lends it.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
pub struct Dmabuf<'a> {
    pub fd: std::os::fd::BorrowedFd<'a>,
    pub width: u32,
    pub height: u32,
    /// Where the frame starts in the buffer and the length of its rows, in bytes.
    pub offset: u32,
    pub pitch: u32,
    /// How the pixels lie in memory, as DRM names it.
    pub modifier: u64,
    /// Red comes before blue.
    pub red_first: bool,
}

/// What the GPU's encoder made of a `Dmabuf`, for as long as the buffer lives.
#[cfg(target_os = "linux")]
pub struct Imported(vaapi::Surface);

/// A part of a frame, in its pixels.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub format: Format,
    pub bitrate: u32,
    pub pace: Pace,
}

pub struct Encoder(Backend);

enum Backend {
    #[cfg(target_os = "macos")]
    VideoToolbox(videotoolbox::Encoder),
    /// VA-API or `OpenH264`, both of which repair only with keyframes. `OpenH264` encodes only
    /// H.264, and its long-term references need camera mode, which halves the quality of
    /// scrolled text.
    #[cfg(not(target_os = "macos"))]
    Pixels {
        encoder: pixels::Encoder,
        /// The GPU's way in for frames that stay on it, when VA-API encodes.
        #[cfg(target_os = "linux")]
        importer: Option<vaapi::Importer>,
    },
}

/// The largest picture, long side by short side, that graphics encode in real time.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const LARGEST_ON_GRAPHICS: (u32, u32) = (4096, 2304);
/// The largest picture that the processor encodes in real time without taking over the computer.
#[cfg(not(target_os = "macos"))]
const LARGEST_ON_PROCESSOR: (u32, u32) = (1920, 1080);

impl Encoder {
    /// The largest picture, long side by short side, that this computer encodes in real time.
    pub fn largest() -> (u32, u32) {
        #[cfg(target_os = "macos")]
        return LARGEST_ON_GRAPHICS;
        #[cfg(target_os = "linux")]
        return if vaapi::encodable().is_some() {
            LARGEST_ON_GRAPHICS
        } else {
            LARGEST_ON_PROCESSOR
        };
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        return LARGEST_ON_PROCESSOR;
    }

    /// Codecs this computer encodes in real time.
    pub fn encodable() -> Vec<Codec> {
        #[cfg(target_os = "macos")]
        return videotoolbox::encodable();
        #[cfg(target_os = "linux")]
        return vaapi::encodable().unwrap_or_else(|| vec![Codec::H264]);
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        return vec![Codec::H264];
    }

    pub fn new(settings: Settings, output: Arc<dyn Output>) -> Self {
        #[cfg(target_os = "macos")]
        return Self(Backend::VideoToolbox(videotoolbox::Encoder::new(
            settings, output,
        )));
        #[cfg(target_os = "linux")]
        let display = vaapi::open();
        #[cfg(target_os = "linux")]
        let importer = display.clone().map(vaapi::Importer::new);
        #[cfg(not(target_os = "macos"))]
        return Self(Backend::Pixels {
            encoder: pixels::Encoder::start(move |shared| {
                #[cfg(target_os = "linux")]
                if let Some(display) = display
                    && vaapi::work(display, settings, output.as_ref(), shared)
                {
                    return;
                }
                openh264::work(settings.bitrate, settings.pace, output.as_ref(), shared);
            }),
            #[cfg(target_os = "linux")]
            importer,
        });
    }

    /// An encoder that makes each picture a sharp keyframe, for stills that stand alone.
    #[cfg(target_os = "macos")]
    pub fn stills(format: Format, output: Arc<dyn Output>) -> Self {
        Self(Backend::VideoToolbox(videotoolbox::Encoder::stills(
            format, output,
        )))
    }

    /// Encodes a picture of `region` of the source, or of all of it, of which `changed` is the
    /// share that differs from the last picture.
    pub fn encode(&mut self, picture: Picture<'_>, region: Option<Region>, changed: f64) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.encode(picture, region, changed),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => encoder.encode(picture, region, changed),
        }
    }

    /// Whether the encoder takes frames that stay on the GPU.
    #[cfg(target_os = "linux")]
    pub fn imports(&self) -> bool {
        match &self.0 {
            Backend::Pixels {
                encoder,
                importer: Some(_),
            } => !pixels::lock(encoder.shared()).gpu_stopped,
            Backend::Pixels { importer: None, .. } => false,
        }
    }

    /// The GPU's surface of a buffer, or `None` when the GPU cannot read it.
    #[cfg(target_os = "linux")]
    pub fn import(&self, buffer: &Dmabuf<'_>) -> Option<Imported> {
        let Backend::Pixels {
            importer: Some(importer),
            ..
        } = &self.0
        else {
            return None;
        };
        importer.import(buffer).map(Imported)
    }

    /// Encodes `crop` of an imported frame, scaled to `size`, as a picture of `region` of the
    /// source, or of all of it. The GPU has read the frame when this returns, so its buffer may
    /// change then. False when the GPU could not, and the frames should come as pixels.
    #[cfg(target_os = "linux")]
    pub fn encode_imported(
        &mut self,
        frame: &Imported,
        crop: Crop,
        size: (usize, usize),
        region: Option<Region>,
        changed: f64,
    ) -> bool {
        let Backend::Pixels {
            encoder,
            importer: Some(importer),
        } = &mut self.0
        else {
            return false;
        };
        importer.encode(encoder.shared(), &frame.0, crop, size, region, changed)
    }

    pub fn want_key(&mut self) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.want_key(),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => encoder.want_key(),
        }
    }

    /// Asks for an anchor that references only marks every viewer holds, or a keyframe when
    /// the stream has no anchors.
    pub fn recover(&mut self) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.recover(),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => encoder.want_key(),
        }
    }

    /// Marks every viewer acknowledged, which the next anchor may reference.
    pub fn held(&mut self, marks: &[u64]) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.held(marks),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { .. } => {
                let _ = marks;
            }
        }
    }

    pub fn set_bitrate(&mut self, bitrate: u32) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.set_bitrate(bitrate),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => encoder.set_bitrate(bitrate),
        }
    }

    pub fn set_pace(&mut self, pace: Pace) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.set_pace(pace),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => encoder.set_pace(pace),
        }
    }

    /// Restarts the encoder with the new format; the next frame is a keyframe.
    pub fn set_format(&mut self, format: Format) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.set_format(format),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => encoder.set_format(format),
        }
    }
}
